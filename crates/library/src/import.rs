//! 拖入导入（见 `docs/05` LIB-08 的拖放：拖入文件/文件夹 → 导入到当前目录）。
//!
//! 唯一写入方：本模块（把外部文件/目录**复制**进库根或指定目录，随后由调用方触发扫描）。
//! 规则：只接受受支持的漫画扩展名；同名冲突追加 ` (2)`、` (3)`…；源文件不被移动或修改。

use std::path::{Path, PathBuf};

use comic_archive::supported_file_extensions;

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 单次导入的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    /// 实际复制进来的文件数。
    pub imported: u32,
    /// 因扩展名不支持或读取失败被跳过的路径（含原因）。
    pub skipped: Vec<String>,
}

impl LibraryStore {
    /// 把外部路径复制进库（`folder_id = None` 表示库根），返回复制结果。
    pub fn import_paths(
        &self,
        paths: &[String],
        folder_id: Option<i64>,
    ) -> Result<ImportResult, LibraryError> {
        let target_dir = match folder_id {
            None => self.root().to_path_buf(),
            Some(folder_id) => {
                let connection = self.connection()?;
                let relative: String = connection
                    .query_row(
                        "SELECT path FROM folder WHERE id = ?1",
                        [folder_id],
                        |row| row.get(0),
                    )
                    .map_err(|_| LibraryError::NotFound(format!("目录 {folder_id}")))?;
                self.root().join(relative)
            }
        };
        std::fs::create_dir_all(&target_dir)?;

        let mut result = ImportResult::default();
        for raw in paths {
            let source = PathBuf::from(raw);
            if !source.exists() {
                result.skipped.push(format!("{raw}（不存在）"));
                continue;
            }
            if source.is_dir() {
                let name = source
                    .file_name()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("导入"));
                let destination = unique_path(&target_dir.join(name));
                if let Err(err) = copy_dir(&source, &destination, &mut result) {
                    result.skipped.push(format!("{raw}（{err}）"));
                }
                continue;
            }
            match copy_supported_file(&source, &target_dir) {
                Ok(true) => result.imported += 1,
                Ok(false) => result.skipped.push(format!("{raw}（不是支持的漫画格式）")),
                Err(err) => result.skipped.push(format!("{raw}（{err}）")),
            }
        }
        tracing::info!(
            imported = result.imported,
            skipped = result.skipped.len(),
            target = %target_dir.display(),
            "拖入导入完成"
        );
        Ok(result)
    }
}

/// 是否为支持的漫画文件。
pub fn is_supported_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| format!(".{}", extension.to_ascii_lowercase()))
        .map(|extension| supported_file_extensions().contains(&extension.as_str()))
        .unwrap_or(false)
}

/// 复制单个受支持的文件；返回是否真的复制了（false = 扩展名不支持）。
pub fn copy_supported_file(source: &Path, target_dir: &Path) -> Result<bool, LibraryError> {
    if !is_supported_file(source) {
        return Ok(false);
    }
    let name = source
        .file_name()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("comic"));
    let destination = unique_path(&target_dir.join(name));
    std::fs::copy(source, &destination)?;
    Ok(true)
}

/// 递归复制目录（只复制受支持的文件，保留子目录结构）。
fn copy_dir(source: &Path, target: &Path, result: &mut ImportResult) -> Result<(), LibraryError> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name();
            copy_dir(&path, &target.join(name), result)?;
            continue;
        }
        match copy_supported_file(&path, target) {
            Ok(true) => result.imported += 1,
            Ok(false) => {}
            Err(err) => result.skipped.push(format!("{}（{err}）", path.display())),
        }
    }
    Ok(())
}

/// 同名时追加 ` (2)`、` (3)`…（不覆盖库内已有文件）。
fn unique_path(candidate: &Path) -> PathBuf {
    if !candidate.exists() {
        return candidate.to_path_buf();
    }
    let stem = candidate
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("comic");
    let extension = candidate
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| format!(".{extension}"))
        .unwrap_or_default();
    for index in 2..1000 {
        let next = candidate.with_file_name(format!("{stem} ({index}){extension}"));
        if !next.exists() {
            return next;
        }
    }
    candidate.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_cbz(path: &Path) {
        let file = std::fs::File::create(path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([5, 5, 5, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
    }

    #[test]
    fn imports_files_into_target_folder_and_renames_conflicts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let incoming = tempfile::tempdir().expect("incoming");
        write_cbz(&incoming.path().join("新书.cbz"));
        std::fs::write(incoming.path().join("readme.txt"), b"x").expect("写文本");

        // 建一个库内目录后导入进去
        std::fs::create_dir_all(dir.path().join("短篇")).expect("建目录");
        let folders = {
            crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
            store.list_folders().expect("目录树")
        };
        let folder_id = folders
            .iter()
            .find(|folder| folder.path == "短篇")
            .expect("短篇目录")
            .id;

        let result = store
            .import_paths(
                &[
                    incoming
                        .path()
                        .join("新书.cbz")
                        .to_string_lossy()
                        .to_string(),
                    incoming
                        .path()
                        .join("readme.txt")
                        .to_string_lossy()
                        .to_string(),
                ],
                Some(folder_id),
            )
            .expect("导入");
        assert_eq!(result.imported, 1, "只导入受支持的格式");
        assert_eq!(result.skipped.len(), 1, "txt 应被跳过并给出原因");
        assert!(
            dir.path().join("短篇/新书.cbz").exists(),
            "应复制到目标目录"
        );

        // 再导一次：同名追加 (2)，不覆盖
        let again = store
            .import_paths(
                &[incoming
                    .path()
                    .join("新书.cbz")
                    .to_string_lossy()
                    .to_string()],
                Some(folder_id),
            )
            .expect("再次导入");
        assert_eq!(again.imported, 1);
        assert!(
            dir.path().join("短篇/新书 (2).cbz").exists(),
            "同名应追加序号"
        );
    }

    #[test]
    fn imports_directories_recursively() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let incoming = tempfile::tempdir().expect("incoming");
        std::fs::create_dir_all(incoming.path().join("合集/第一卷")).expect("建源目录");
        write_cbz(&incoming.path().join("合集/第一卷/01.cbz"));
        write_cbz(&incoming.path().join("合集/cover.cbz"));
        std::fs::write(incoming.path().join("合集/notes.txt"), b"x").expect("写文本");

        let result = store
            .import_paths(
                &[incoming.path().join("合集").to_string_lossy().to_string()],
                None,
            )
            .expect("导入目录");
        assert_eq!(result.imported, 2, "递归导入 2 个漫画，忽略 txt");
        assert!(dir.path().join("合集/第一卷/01.cbz").exists());
        assert!(dir.path().join("合集/cover.cbz").exists());
    }
}
