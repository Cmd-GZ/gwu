//! 在目标目录暂存并用普通锁加载器复核，最后一步才替换旧锁。
use std::{fs, io, io::Write, path::Path, process};

use super::{Bundle, Snapshot};
use gwu_wasm_host::Cache;

fn check_target(path: &Path) -> Result<Option<fs::Permissions>, String> {
    if matches!(
        path.file_name().and_then(|s| s.to_str()),
        Some("core.json" | "catalog.json")
    ) || path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wasm"))
    {
        return Err(format!("不能将房间声明或模块用作锁文件 {}", path.display()));
    }
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("无法检查锁文件 {}，{e}", path.display())),
        Ok(meta) if !meta.is_file() || meta.permissions().readonly() => {
            Err(format!("锁文件必须是可写的普通文件 {}", path.display()))
        }
        // 已替换的 Wasm 可能不再符合旧摘要。只识别锁的结构，避免误覆盖其他文件。
        Ok(meta) => Snapshot::read(path)
            .map(|_| Some(meta.permissions()))
            .map_err(|e| format!("拒绝覆盖非房间锁文件 {}，{e}", path.display())),
    }
}

impl Bundle {
    /// 使用已有目录。更新失败时保留原锁，成功时目标只会指向完整的新锁。
    pub fn save_lock(&self, root: &Path, target: &Path, cache: &mut Cache) -> Result<(), String> {
        let mut name = target.file_name().ok_or("需要锁文件名")?.to_owned();
        name.push(format!(".{}.pending", process::id()));
        let pending = target.with_file_name(name);
        let mut options = fs::File::options();
        // 暂存期间仅允许本人读写。发布前沿用旧锁的访问权限。
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options
            .write(true)
            .create_new(true)
            .open(&pending)
            .map_err(|e| format!("无法暂存锁文件 {}，{e}", target.display()))?;
        let result = (|| {
            file.write_all(self.snapshot().as_bytes())
                .and_then(|()| file.sync_all())
                .map_err(|e| format!("无法写入锁文件 {}，{e}", target.display()))?;
            drop(file);
            Bundle::load(root, Some(&pending), cache)?;
            if let Some(permissions) = check_target(target)? {
                fs::set_permissions(&pending, permissions)
                    .map_err(|e| format!("无法沿用锁文件 {} 的权限，{e}", target.display()))?;
            }
            fs::rename(&pending, target)
                .map_err(|e| format!("无法发布锁文件 {}，{e}", target.display()))
        })();
        if let Err(error) = result {
            fs::remove_file(&pending)
                .map_err(|e| format!("{error}，无法清理 {}，{e}", pending.display()))?;
            return Err(error);
        }
        Ok(())
    }
}
