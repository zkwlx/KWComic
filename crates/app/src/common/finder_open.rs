//! Finder 打开文件（macOS Apple Event）——`docs/12` GAP-P2-3。
//!
//! 用途：双击漫画 / Finder「打开方式」/ 拖到 Dock 图标时，macOS 通过 Apple Event
//! （`aevt`/`odoc`）把文件交给应用。Slint 用的 winit 后端在 macOS 上的
//! `NSApplicationDelegate` 只实现 `applicationDidFinishLaunching:` 与
//! `applicationWillTerminate:`，没有 `application:openURLs:`，事件会被系统丢掉；
//! 这里在启动早期给那个 delegate 的**运行时类**补上该方法（`class_addMethod`），
//! 路径经 mpsc 回到 UI 线程。
//!
//! 数据来源：AppKit 的 `-[NSApplicationDelegate application:openURLs:]`。
//! 消费方：`library::run` / `reader::run` 里的轮询定时器（`FinderOpenChannel::drain`）。
//!
//! 注意：`class_addMethod` 与 Objective-C runtime 交互没有安全封装，所以本文件与
//! `common/about_panel.rs` 是仅有的两个允许 `unsafe` 的文件；其余代码仍受
//! `[lints.rust] unsafe_code = "deny"` 约束。
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, OnceLock};

/// AppKit 投递进来的路径（已到达的部分）；`drain` 不阻塞、可以重复调用。
pub struct FinderOpenChannel {
    receiver: Mutex<Receiver<PathBuf>>,
}

impl FinderOpenChannel {
    /// 取走当前积压的路径（没有则返回空 Vec）。
    pub fn drain(&self) -> Vec<PathBuf> {
        let Ok(receiver) = self.receiver.lock() else {
            return Vec::new();
        };
        receiver.try_iter().collect()
    }
}

/// 处理器收到的路径先落到这里：IMP 是自由函数，捕获不了闭包。
static SENDER: OnceLock<Mutex<Sender<PathBuf>>> = OnceLock::new();

/// 安装 Finder 打开处理器；重复调用返回 `None`。
///
/// 必须在主线程、且在 Slint 后端（winit）建好事件循环之后调用——那时
/// `NSApplication` 上才挂着 winit 的 delegate。
#[cfg(not(target_os = "macos"))]
pub fn install() -> Option<FinderOpenChannel> {
    // 其它平台的文件关联走各自的原生机制；Windows/Linux 打包未做（`docs/12` P3-4）。
    None
}

/// 安装 Finder 打开处理器；重复调用返回 `None`。
///
/// 必须在主线程、且在 Slint 后端（winit）建好事件循环之后调用——那时
/// `NSApplication` 上才挂着 winit 的 delegate。
#[cfg(target_os = "macos")]
pub fn install() -> Option<FinderOpenChannel> {
    use std::sync::mpsc::channel;

    let (sender, receiver) = channel();
    if SENDER.set(Mutex::new(sender)).is_err() {
        tracing::debug!("Finder 打开处理器已安装过，跳过");
        return None;
    }
    if !macos::install_delegate_hook() {
        return None;
    }
    Some(FinderOpenChannel {
        receiver: Mutex::new(receiver),
    })
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::PathBuf;

    use objc2::MainThreadMarker;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::sel;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSArray, NSURL};

    use super::SENDER;

    /// `-[NSApplicationDelegate application:openURLs:]` 的 C 实现（类型编码 `v@:@@`）。
    ///
    /// 不能 panic 穿过 FFI：全程用 `Option`/`Result` 判空，不 `unwrap`。
    unsafe extern "C-unwind" fn open_urls_imp(
        _delegate: *mut AnyObject,
        _cmd: Sel,
        _application: *mut AnyObject,
        urls: *mut AnyObject,
    ) {
        if urls.is_null() {
            return;
        }
        // SAFETY: AppKit 保证 `urls` 在本次调用期间有效，且类型是 `NSArray<NSURL>`
        //（`application:openURLs:` 的声明如此）。
        let urls: &NSArray<NSURL> = unsafe { &*urls.cast::<NSArray<NSURL>>() };
        let Some(sender) = SENDER.get() else {
            return;
        };
        let Ok(sender) = sender.lock() else {
            return;
        };
        for url in urls.iter() {
            let Some(path) = url.path() else {
                continue;
            };
            // 接收端只在应用退出时消失：投递失败直接停手，避免在 FFI 里等。
            if sender.send(PathBuf::from(path.to_string())).is_err() {
                break;
            }
        }
    }

    /// 给 winit 的 delegate 类补 `application:openURLs:`；已存在或装不上时返回 false。
    pub(super) fn install_delegate_hook() -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            tracing::warn!("Finder 打开处理器必须在主线程安装");
            return false;
        };
        let app = NSApplication::sharedApplication(mtm);
        let Some(delegate) = app.delegate() else {
            tracing::warn!("NSApplication 还没有 delegate（winit 版本变化？），Finder 打开不生效");
            return false;
        };
        // SAFETY: delegate 是有效的 Objective-C 对象；`Retained` 保证它在本次调用期间存活。
        let delegate_object: &AnyObject =
            unsafe { &*objc2::rc::Retained::as_ptr(&delegate).cast::<AnyObject>() };
        let class = delegate_object.class();
        let selector = sel!(application:openURLs:);
        if class.instance_method(selector).is_some() {
            tracing::warn!(
                class = %class.name().to_string_lossy(),
                "delegate 已有 application:openURLs:，Finder 打开交给它处理"
            );
            return false;
        }
        // SAFETY: 函数指针与 `Imp`（`unsafe extern "C-unwind" fn()`）都是 8 字节，转换只是抹掉
        // 参数类型——类型编码 `v@:@@"` 与 IMP 的参数（self/_cmd/NSApplication*/NSArray<NSURL>*）
        // 一致；类由 winit 注册、进程内唯一，不会被释放。
        let imp: Imp = unsafe { std::mem::transmute(open_urls_imp as *const ()) };
        let added = unsafe {
            objc2::ffi::class_addMethod(
                class as *const AnyClass as *mut AnyClass,
                selector,
                imp,
                c"v@:@@".as_ptr(),
            )
        };
        if !added.as_bool() {
            tracing::warn!(
                class = %class.name().to_string_lossy(),
                "给 delegate 加 application:openURLs: 失败，Finder 打开不生效"
            );
            return false;
        }
        tracing::info!(
            class = %class.name().to_string_lossy(),
            "已给 winit 的 NSApplicationDelegate 补上 application:openURLs:（Finder 双击/打开方式）"
        );
        true
    }
}
