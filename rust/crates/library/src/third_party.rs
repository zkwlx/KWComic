//! 第三方阅读器集成（见 `docs/05` LIB-34）：命令模板 → 参数数组 → spawn（不经 shell）。
//!
//! 数据来源：设置项 `thirdPartyReaderCommand`（用户填写的模板）与当前漫画的路径/页码/库根。
//! 唯一写入方：本模块（子进程启动；不写库）。消费方：`library_open_third_party` / `_check_third_party` IPC 与右键菜单。

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::LibraryError;

/// 模板占位符（docs/05 LIB-34 规定三个）。
pub const COMIC_PATH_PLACEHOLDER: &str = "{comic_file_path}";
pub const PAGE_PLACEHOLDER: &str = "{page}";
pub const LIBRARY_ROOT_PLACEHOLDER: &str = "{library_root}";
/// 启动失败时读取 stderr 的等待时长与摘要上限。
/// 注意：macOS 对「刚写出来的可执行文件」有首次执行检查，可能卡住几百毫秒，
/// 因此这个窗口只用来识别「立刻失败」的程序，仍在运行的进程一律视为启动成功。
const EXIT_PROBE: Duration = Duration::from_millis(500);
const STDERR_SUMMARY_CHARS: usize = 500;

/// 模板变量取值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThirdPartyValues {
    pub comic_file_path: String,
    pub page: Option<u32>,
    pub library_root: String,
}

/// 解析结果：程序 + 参数数组（交给 `Command` 直接 spawn，不经过 shell）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThirdPartyCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// 校验模板：非空、含 `{comic_file_path}`、引号闭合、程序段非空。
pub fn validate_third_party_template(template: &str) -> Result<(), LibraryError> {
    if template.trim().is_empty() {
        return Err(LibraryError::Invalid(
            "还没有填写第三方阅读器命令".to_string(),
        ));
    }
    if !template.contains(COMIC_PATH_PLACEHOLDER) {
        return Err(LibraryError::Invalid(format!(
            "模板必须包含 {COMIC_PATH_PLACEHOLDER}，否则程序不知道要打开哪本漫画"
        )));
    }
    let tokens = tokenize_template(template)?;
    if tokens
        .first()
        .is_none_or(|program| program.trim().is_empty())
    {
        return Err(LibraryError::Invalid("模板里没有可执行的程序".to_string()));
    }
    Ok(())
}

/// 命令模板 → 参数数组；`{comic_file_path}` / `{page}` / `{library_root}` 在**每个**参数里替换。
pub fn build_third_party_command(
    template: &str,
    values: &ThirdPartyValues,
) -> Result<ThirdPartyCommand, LibraryError> {
    validate_third_party_template(template)?;
    let mut tokens = tokenize_template(template)?
        .into_iter()
        .map(|token| substitute(&token, values))
        .collect::<Vec<_>>();
    let program = tokens.remove(0);
    Ok(ThirdPartyCommand {
        program,
        args: tokens,
    })
}

/// 启动第三方阅读器；程序不存在 / 立刻非零退出都给出明确错误（含 stderr 摘要）。
pub fn spawn_third_party(template: &str, values: &ThirdPartyValues) -> Result<(), LibraryError> {
    let command = build_third_party_command(template, values)?;
    if !Path::new(&command.program).exists() {
        return Err(LibraryError::NotFound(format!(
            "找不到第三方阅读器: {}",
            command.program
        )));
    }
    let mut child = Command::new(&command.program)
        .args(&command.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            LibraryError::Invalid(format!("启动 {} 失败: {error}", command.program))
        })?;
    // 有些「程序」其实是立刻失败的脚本：短暂等待，拿到 stderr 后给出摘要
    let deadline = Instant::now() + EXIT_PROBE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let summary = read_stderr_summary(&mut child);
                return Err(LibraryError::Invalid(if summary.is_empty() {
                    format!("第三方阅读器退出码 {status}")
                } else {
                    format!("第三方阅读器退出码 {status}: {summary}")
                }));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            // 还在运行 = 正常启动；交给后台线程回收，避免僵尸进程
            Ok(None) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(error) => {
                return Err(LibraryError::Io(error));
            }
        }
    }
}

fn read_stderr_summary(child: &mut Child) -> String {
    let Some(mut stderr) = child.stderr.take() else {
        return String::new();
    };
    let mut text = String::new();
    let _ = stderr.read_to_string(&mut text);
    text.trim().chars().take(STDERR_SUMMARY_CHARS).collect()
}

fn substitute(token: &str, values: &ThirdPartyValues) -> String {
    let page = values
        .page
        .map_or_else(String::new, |page| page.to_string());
    token
        .replace(COMIC_PATH_PLACEHOLDER, &values.comic_file_path)
        .replace(PAGE_PLACEHOLDER, &page)
        .replace(LIBRARY_ROOT_PLACEHOLDER, &values.library_root)
}

/// 按空格切分参数，支持双引号包裹（引号内保留空格），`\"` 转义引号。
///
/// 不接受 shell 语法：`;` `|` `$(...)` 都只是普通字符，原样传给程序，因此没有注入面。
fn tokenize_template(template: &str) -> Result<Vec<String>, LibraryError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    for character in template.chars() {
        if escaped {
            current.push(character);
            escaped = false;
            continue;
        }
        match character {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ' ' | '\t' | '\n' if !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            other => current.push(other),
        }
    }
    if in_quotes {
        return Err(LibraryError::Invalid(
            "命令模板里的引号没有闭合".to_string(),
        ));
    }
    if escaped {
        current.push('\\');
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn values() -> ThirdPartyValues {
        ThirdPartyValues {
            comic_file_path: "/comics/Starfall/Starfall 006.cbz".to_string(),
            page: Some(12),
            library_root: "/comics".to_string(),
        }
    }

    fn write_script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, body).expect("写脚本");
        let mut permissions = std::fs::metadata(&path).expect("元数据").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("权限");
        path
    }

    #[test]
    fn validates_template_shape() {
        assert!(validate_third_party_template("").is_err());
        assert!(
            validate_third_party_template("/usr/bin/true").is_err(),
            "缺占位符"
        );
        assert!(
            validate_third_party_template("/usr/bin/true \"{comic_file_path}").is_err(),
            "引号未闭合"
        );
        assert!(
            validate_third_party_template(
                "/Applications/Panels.app/Contents/MacOS/Panels \"{comic_file_path}\""
            )
            .is_ok()
        );
    }

    #[test]
    fn tokenizes_quotes_and_substitutes_every_placeholder() {
        let command = build_third_party_command(
            "/usr/bin/open -a \"/Applications/My Reader.app\" --args \"{comic_file_path}\" {page} \"{library_root}\"",
            &values(),
        )
        .expect("构建");
        assert_eq!(command.program, "/usr/bin/open");
        assert_eq!(
            command.args,
            vec![
                "-a",
                "/Applications/My Reader.app",
                "--args",
                "/comics/Starfall/Starfall 006.cbz",
                "12",
                "/comics",
            ]
        );
    }

    #[test]
    fn keeps_shell_metacharacters_inside_a_single_argument() {
        // 关键验收：路径里的 ; rm -rf 只是普通字符，不会被当成命令分隔符
        let command = build_third_party_command(
            "/usr/bin/true \"{comic_file_path}\"",
            &ThirdPartyValues {
                comic_file_path: "/comics/a; rm -rf ~ $(whoami).cbz".to_string(),
                page: None,
                library_root: "/comics".to_string(),
            },
        )
        .expect("构建");
        assert_eq!(command.args, vec!["/comics/a; rm -rf ~ $(whoami).cbz"]);
    }

    #[test]
    fn spawns_true_successfully_and_reports_missing_program() {
        spawn_third_party("/usr/bin/true \"{comic_file_path}\"", &values())
            .expect("true 应立即成功退出");
        let error = spawn_third_party("/definitely/not/here \"{comic_file_path}\"", &values())
            .expect_err("不存在的程序应报错");
        assert!(error.to_string().contains("找不到第三方阅读器"), "{error}");
    }

    #[test]
    fn passes_exact_argument_array_to_script() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = dir.path().join("args.txt");
        let script = write_script(
            dir.path(),
            "record.sh",
            &format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", log.display()),
        );
        spawn_third_party(
            &format!(
                "{} \"{{comic_file_path}}\" --page {{page}}",
                script.display()
            ),
            &values(),
        )
        .expect("脚本应成功");
        // spawn 只保证「已启动」；等脚本把参数写完（macOS 首次执行检查可能较慢）
        let deadline = Instant::now() + Duration::from_secs(10);
        while !log.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let recorded = std::fs::read_to_string(&log).expect("读取记录");
        assert_eq!(
            recorded.lines().collect::<Vec<_>>(),
            vec!["/comics/Starfall/Starfall 006.cbz", "--page", "12"]
        );
    }

    #[test]
    fn fails_fast_script_includes_stderr_summary() {
        let dir = tempfile::tempdir().expect("tempdir");
        let script = write_script(
            dir.path(),
            "fail.sh",
            "#!/bin/sh\necho 'cannot open library: permission denied' >&2\nexit 3\n",
        );
        let template = format!("{} \"{{comic_file_path}}\"", script.display());
        // 先跑一次让系统完成首次执行检查（结果忽略），第二次才能真正量到退出码
        let _ = spawn_third_party(&template, &values());
        let error = spawn_third_party(&template, &values()).expect_err("非零退出应报错");
        let message = error.to_string();
        assert!(message.contains("退出码"), "{message}");
        assert!(message.contains("permission denied"), "{message}");
    }
}
