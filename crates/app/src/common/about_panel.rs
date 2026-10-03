//! macOS 系统菜单「About KWComic」→ 应用内「关于」对话框（用户 2026-10-03 反馈）。
//!
//! 背景：Slint 的 winit 后端在 macOS 上会自动补一段默认应用菜单（`i-slint-backend-winit` 的
//! `create_default_app_menu`），其中 About 项是 `muda::PredefinedMenuItem::about`——被点击时
//! muda 直接调 `-[NSApplication orderFrontStandardAboutPanel:]`，弹的是**系统样式**面板，
//! 与应用内「更多 → 关于」的 Slint 对话框长得不一样。
//!
//! 做法：启动时用 `class_replaceMethod` 把 `-[NSApplication orderFrontStandardAboutPanel:]`
//! 换成自己的实现，**直接**调用安装时给的回调（AppKit 的菜单动作在主线程执行，回调里就
//! 是 Slint 的事件循环线程）。不做轮询——轮询会让系统菜单的弹窗比应用内菜单慢几十到几百
//! 毫秒（用户 2026-10-03 反馈）。不改 NSMenu 对象，所以 Slint 重建菜单也不会失效。
//!
//! 消费方：`library::run`（书库）。阅读器没有应用内关于对话框，不装这个钩子。
//!
//! 注意：与 `common/finder_open.rs` 一样，这是允许 `unsafe` 的个别文件——ObjC runtime
//! 交互没有安全封装；其余代码仍受 `[lints.rust] unsafe_code = "deny"` 约束。
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    /// 主线程上的「打开关于对话框」回调。AppKit 的菜单动作在主线程执行，所以 IMP 直接调用它，
    /// 与点击应用内菜单同一条路径、零额外延迟。
    static ON_ABOUT_CLICKED: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// 钩子只装一次（重复调用只替换回调）。
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// 非 macOS：没有系统应用菜单，只记下回调（不安装任何钩子）。
#[cfg(not(target_os = "macos"))]
pub fn install(on_about_clicked: impl Fn() + 'static) {
    ON_ABOUT_CLICKED.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(on_about_clicked));
    });
}

/// 接管系统关于面板：点系统菜单里的 About 时**立即**调用 `on_about_clicked`（主线程）。
#[cfg(target_os = "macos")]
pub fn install(on_about_clicked: impl Fn() + 'static) {
    use objc2::ClassType;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::sel;
    use objc2_app_kit::NSApplication;

    ON_ABOUT_CLICKED.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(on_about_clicked));
    });
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }

    /// `-[NSApplication orderFrontStandardAboutPanel:]` 的替换实现（类型编码 `v@:@`）。
    ///
    /// 不 panic 穿过 FFI：回调包在 `catch_unwind` 里，失败只记日志。
    unsafe extern "C-unwind" fn show_about_imp(
        _application: *mut AnyObject,
        _cmd: Sel,
        _sender: *mut AnyObject,
    ) {
        let called = ON_ABOUT_CLICKED.with(|slot| {
            let Ok(slot) = slot.try_borrow() else {
                return false;
            };
            let Some(on_clicked) = slot.as_ref() else {
                return false;
            };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_clicked())).is_ok()
        });
        if !called {
            tracing::warn!("系统「关于」被点击，但没有可用的回调（安装时机或线程不对？）");
        }
    }

    let class = NSApplication::class();
    let selector = sel!(orderFrontStandardAboutPanel:);
    // SAFETY: 函数指针与 `Imp`（`unsafe extern "C-unwind" fn()`）都是 8 字节，转换只是抹掉参数
    // 类型；实参列表（self / _cmd / sender）与类型编码 `v@:@` 一致。`NSApplication` 由 AppKit
    // 注册、进程内唯一，不会被释放。
    let imp: Imp = unsafe { std::mem::transmute(show_about_imp as *const ()) };
    let replaced = unsafe {
        objc2::ffi::class_replaceMethod(
            class as *const AnyClass as *mut AnyClass,
            selector,
            imp,
            c"v@:@".as_ptr(),
        )
    };
    match replaced {
        Some(_) => {
            tracing::info!(class = %class.name().to_string_lossy(), "系统菜单「关于」已接管：改开应用内对话框")
        }
        // 方法原本不在 NSApplication 上时 `class_replaceMethod` 会新建它，同样生效
        None => {
            tracing::warn!(class = %class.name().to_string_lossy(), "NSApplication 没有 orderFrontStandardAboutPanel:，已新建同名方法接管")
        }
    }
}
