//! 一个自包含目录只保存选择过的 Wasm 字节和一份可由原加载器直接读取的锁。
//! 它不共享可写文件，不需要全局安装数据库，也不回收别的目录中的文件。
use std::{collections::BTreeMap, fs, io::Write, path::Path};

use super::{Bundle, MAX_MODULE, Snapshot, artifact, json};
use gwu_wasm_host::Cache;

fn create(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::File::create_new(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| format!("无法创建 {}，{e}", path.display()))
}

impl Bundle {
    /// 从原目录重新核对当前绑定的文件。仅写入全新的目的目录，以最终锁为完成标记。
    pub fn export(&self, root: &Path, destination: &Path, cache: &mut Cache) -> Result<(), String> {
        let mut lock: Snapshot =
            json::decode(self.snapshot.as_bytes()).map_err(|e| e.to_string())?;
        let mut inputs = artifact::Files::new(root, true)?;
        let mut selected = BTreeMap::new();
        for module in &mut lock.modules {
            let source = &mut module.source;
            // 每条原引用都要校验，哪怕两个路径曾有相同摘要。
            inputs
                .load(source, MAX_MODULE)
                .map_err(|e| format!("模块「{}」，{e}", module.id))?;
            let digest = source.sha256.as_deref().ok_or("导出时缺少模块摘要")?;
            let name = format!("{digest}.wasm");
            selected
                .entry(name.clone())
                .or_insert_with(|| source.clone());
            source.file = name;
        }
        let text = lock.text()?;
        // 若缺失文件、内容变化或新锁超过上限，到这里之前不会创建任何目录。
        fs::create_dir(destination)
            .map_err(|e| format!("需要全新的导出目录 {}，{e}", destination.display()))?;
        for (name, mut source) in selected {
            let bytes = inputs.load(&mut source, MAX_MODULE)?;
            create(&destination.join(name), bytes)?;
        }
        drop(inputs);
        let pending = destination.join(".room.lock.pending");
        create(&pending, text.as_bytes())?;
        // 重用真实的锁加载器，不允许仅凭导出过程成功就报告可重新装配。
        Bundle::load(destination, Some(&pending), cache)?;
        fs::rename(pending, destination.join("room.lock.json"))
            .map_err(|e| format!("无法发布导出锁，{e}"))
    }
}
