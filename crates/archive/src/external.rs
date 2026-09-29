//! 外部 `7z` / `unrar` 后备后端（M8-3，可选开启）。
//!
//! 数据来源：磁盘上的归档文件；消费方：`open_path_with_fallback`（阅读器在设置开启时使用）。
//! 思路：内置后端解不开时，调用系统里的 `7z`/`unrar` 解到临时目录，再按「目录即漫画」读取；
//! 临时目录的所有权挂在返回的页来源上，来源释放时自动清理。

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::ArchiveError;
use crate::filter::ArchiveFormat;
use crate::folder::FolderPageSource;
use crate::source::{PageMeta, PageSource};

/// 支持的外部工具。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalKind {
    SevenZip,
    Unrar,
}

/// 找到的外部工具。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTool {
    pub kind: ExternalKind,
    pub program: PathBuf,
}

/// 按格式挑工具：7z/CB7 → `7z` 系列，RAR/CBR → `unrar`。
pub fn detect(format: ArchiveFormat) -> Option<ExternalTool> {
    let (kind, names): (ExternalKind, &[&str]) = match format {
        ArchiveFormat::SevenZip => (ExternalKind::SevenZip, &["7z", "7zz", "7za"]),
        ArchiveFormat::Rar => (ExternalKind::Unrar, &["unrar", "unar"]),
        _ => return None,
    };
    names
        .iter()
        .find_map(|name| search_path(name))
        .map(|program| ExternalTool { kind, program })
}

/// 在 PATH 与常见安装位置里找可执行文件。
fn search_path(name: &str) -> Option<PathBuf> {
    const EXTRA_DIRS: [&str; 4] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            let candidate = Path::new(dir).join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    EXTRA_DIRS
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| candidate.is_file())
}

/// 解压到 `dest`（不存在时创建）。失败时把 stderr 摘要带进错误。
pub fn extract(tool: &ExternalTool, archive: &Path, dest: &Path) -> Result<(), ArchiveError> {
    std::fs::create_dir_all(dest)?;
    let mut command = Command::new(&tool.program);
    match tool.kind {
        // 7z：x 解压（保留目录结构）、-y 全部确认、-o 指定输出目录
        ExternalKind::SevenZip => {
            command
                .arg("x")
                .arg("-y")
                .arg(format!("-o{}", dest.display()))
                .arg(archive);
        }
        // unrar：x 解压、-o+ 覆盖、-idq 静默
        ExternalKind::Unrar => {
            command
                .arg("x")
                .arg("-o+")
                .arg("-idq")
                .arg(archive)
                .arg(dest);
        }
    }
    let output = command.output().map_err(|error| {
        ArchiveError::Unsupported(format!("调用 {} 失败: {error}", tool.program.display()))
    })?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let summary: String = stderr.trim().chars().take(300).collect();
    Err(ArchiveError::Corrupt {
        page: None,
        detail: if summary.is_empty() {
            format!("{} 退出码 {}", tool.program.display(), output.status)
        } else {
            format!("{} 解压失败: {summary}", tool.program.display())
        },
    })
}

/// 解到临时目录并返回可读的页来源（临时目录随来源一起释放）。
pub fn open_external(
    archive: &Path,
    tool: &ExternalTool,
) -> Result<ExternalPageSource, ArchiveError> {
    let temp = tempfile::tempdir()?;
    extract(tool, archive, temp.path())?;
    let inner = FolderPageSource::open(temp.path())?;
    if inner.page_count() == 0 {
        return Err(ArchiveError::Corrupt {
            page: None,
            detail: format!("{} 没有解出任何图片", archive.display()),
        });
    }
    Ok(ExternalPageSource { _temp: temp, inner })
}

/// 外部工具解出的页来源。
#[derive(Debug)]
pub struct ExternalPageSource {
    _temp: tempfile::TempDir,
    inner: FolderPageSource,
}

impl PageSource for ExternalPageSource {
    fn page_count(&self) -> usize {
        self.inner.page_count()
    }

    fn page_name(&self, index: usize) -> Option<&str> {
        self.inner.page_name(index)
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>, ArchiveError> {
        self.inner.read_page(index)
    }

    fn page_meta(&self, index: usize) -> Option<PageMeta> {
        self.inner.page_meta(index)
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Folder
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// 用脚本冒充外部工具：把 PNG 写进 `-o` 指定的目录（7z 风格参数）。
    fn write_fake_seven_zip(dir: &Path, failing: bool) -> ExternalTool {
        let program = dir.join("fake-7z");
        let body = if failing {
            "#!/bin/sh\necho 'fake: bad archive' >&2\nexit 2\n".to_string()
        } else {
            "#!/bin/sh\nfor arg in \"$@\"; do case \"$arg\" in -o*) dest=\"${arg#-o}\";; esac; done\nmkdir -p \"$dest\"\nprintf 'PNGDATA' > \"$dest/001.png\"\nprintf 'PNGDATA2' > \"$dest/002.png\"\n".to_string()
        };
        std::fs::write(&program, body).expect("写脚本");
        let mut permissions = std::fs::metadata(&program).expect("元数据").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&program, permissions).expect("权限");
        ExternalTool {
            kind: ExternalKind::SevenZip,
            program,
        }
    }

    #[test]
    fn extracts_with_arguments_and_reads_pages() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = dir.path().join("book.cb7");
        std::fs::File::create(&archive)
            .and_then(|mut file| file.write_all(b"not really 7z"))
            .expect("写文件");
        let tool = write_fake_seven_zip(dir.path(), false);

        let source = open_external(&archive, &tool).expect("解压");
        assert_eq!(source.page_names(), vec!["001.png", "002.png"]);
        assert_eq!(source.read_page(0).expect("第 1 页"), b"PNGDATA");
    }

    #[test]
    fn failing_tool_reports_stderr_summary() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = dir.path().join("broken.cbr");
        std::fs::File::create(&archive).expect("写文件");
        let tool = write_fake_seven_zip(dir.path(), true);
        let error = open_external(&archive, &tool).expect_err("应报错");
        let message = error.to_string();
        assert!(message.contains("fake: bad archive"), "{message}");
    }

    #[test]
    fn detect_returns_none_for_formats_without_external_tools() {
        assert!(detect(ArchiveFormat::Zip).is_none());
        assert!(detect(ArchiveFormat::Folder).is_none());
    }
}
