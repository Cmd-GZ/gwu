//! 本地清单引用的文件。校验、编译和解析共用一次读取的字节。
use std::collections::{BTreeMap, btree_map::Entry};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub file: String,
    pub sha256: Option<String>,
}

/// 限长读取调用方选定的文件。清单内的相对路径通过 [Files::load] 解析。
pub fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    if !path.is_file() {
        return Err(format!("缺少文件 {}", path.display()));
    }
    let mut bytes = Vec::new();
    let probe = (limit as u64).saturating_add(1);
    File::open(path)
        .and_then(|file| file.take(probe).read_to_end(&mut bytes))
        .map_err(|e| format!("{}，{e}", path.display()))?;
    if bytes.len() > limit {
        return Err(format!("文件过大 {}", path.display()));
    }
    Ok(bytes)
}

/// 一次装配按规范路径读取，按实际内容留存。不同声明仍须各自通过大小与摘要检查。
/// 下一次装配使用新实例，重新检查磁盘。它与跨装配共享的编译缓存生命周期不同。
pub struct Files {
    root: PathBuf,
    locked: bool,
    paths: BTreeMap<String, PathBuf>,
    digests: BTreeMap<PathBuf, String>,
    contents: BTreeMap<String, Vec<u8>>,
}

impl Files {
    pub fn new(root: &Path, locked: bool) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("{}，{e}", root.display()))?;
        Ok(Self {
            root,
            locked,
            paths: BTreeMap::new(),
            digests: BTreeMap::new(),
            contents: BTreeMap::new(),
        })
    }

    pub fn load(&mut self, source: &mut Source, limit: usize) -> Result<&[u8], String> {
        let name = &source.file;
        let relative = Path::new(name);
        if name.is_empty()
            || !relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(format!("需要相对文件路径 {name}"));
        }
        // 首次解析按原始拼写区分。Path 的相等比较会忽略尾随分隔符，
        // 不能让先读过的普通文件掩盖后续无效的目录访问。内容再按规范路径复用。
        let path = match self.paths.entry(name.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let path = self
                    .root
                    .join(relative)
                    .canonicalize()
                    .map_err(|e| format!("{name}，{e}"))?;
                if !path.starts_with(&self.root) {
                    return Err(format!("文件不在本地实验目录内 {name}"));
                }
                entry.insert(path)
            }
        };
        let digest = match self.digests.entry(path.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                // 即使声明给出了已知摘要，新路径也必须实际读取并核对。
                let bytes = read(path, limit)?;
                let digest = format!("{:x}", Sha256::digest(&bytes));
                match self.contents.entry(digest.clone()) {
                    Entry::Vacant(content) => {
                        content.insert(bytes);
                    }
                    Entry::Occupied(content) if *content.get() != bytes => {
                        return Err(format!("{name} 与已有文件摘要相同但内容不同"));
                    }
                    Entry::Occupied(_) => {}
                }
                entry.insert(digest)
            }
        };
        let bytes = &self.contents[digest];
        if bytes.len() > limit {
            return Err(format!("文件过大 {}", path.display()));
        }
        match &source.sha256 {
            Some(expected) if expected != digest => {
                return Err(format!("{name} 的 SHA-256 与声明不符"));
            }
            None if self.locked => return Err(format!("{name} 未锁定 SHA-256")),
            None => source.sha256 = Some(digest.clone()),
            Some(_) => {}
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(file: &str) -> Source {
        Source {
            file: file.into(),
            sha256: None,
        }
    }

    #[test]
    fn one_load_pins_bytes_but_checks_every_reference() {
        let dir = std::env::temp_dir().join(format!("gwu-pinned-source-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("item");
        std::fs::write(&file, b"left").unwrap();
        let mut first = Files::new(&dir, false).unwrap();
        let mut a = source("item");
        assert_eq!(first.load(&mut a, 4).unwrap(), b"left");
        std::fs::write(&file, b"right").unwrap();
        let mut second = Files::new(&dir, false).unwrap();
        let mut b = source("item");
        assert_eq!(second.load(&mut b, 5).unwrap(), b"right");
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert_ne!(a.sha256, b.sha256);
        assert!(first.load(&mut b, 5).is_err());
        let mut c = source("item");
        assert!(first.load(&mut c, 3).is_err());
        assert_eq!(c.sha256, None);
        assert_eq!(first.load(&mut c, 4).unwrap(), b"left");
        assert_eq!(a.sha256, c.sha256);
    }

    #[test]
    fn identical_copies_share_bytes_after_each_path_is_checked() {
        let dir = std::env::temp_dir().join(format!("gwu-file-copy-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("one"), b"same").unwrap();
        std::fs::write(dir.join("two"), b"same").unwrap();
        std::fs::write(dir.join("other"), b"else").unwrap();
        let mut files = Files::new(&dir, true).unwrap();
        let mut pinned = Source {
            file: "one".into(),
            sha256: Some(format!("{:x}", Sha256::digest(b"same"))),
        };
        let first = files.load(&mut pinned, 4).unwrap().as_ptr();
        pinned.file = "two".into();
        assert!(files.load(&mut pinned, 3).is_err());
        assert_eq!(files.load(&mut pinned, 4).unwrap().as_ptr(), first);
        assert!(files.load(&mut source("two"), 4).is_err());
        pinned.file = "other".into();
        assert!(files.load(&mut pinned, 4).unwrap_err().contains("SHA-256"));
        pinned.file = "missing".into();
        assert!(files.load(&mut pinned, 4).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn size_limits_and_lock_failures_leave_the_declaration_unchanged() {
        let root = Path::new(".");
        let mut files = Files::new(root, false).unwrap();
        let mut pinned = Files::new(root, true).unwrap();
        let mut file = source("src/lib.rs");
        let bytes = include_bytes!("lib.rs");
        assert!(
            files
                .load(&mut file, bytes.len() - 1)
                .unwrap_err()
                .starts_with("文件过大")
        );
        assert_eq!(
            pinned.load(&mut file, bytes.len()).unwrap_err(),
            "src/lib.rs 未锁定 SHA-256"
        );
        assert_eq!(file.sha256, None);
        assert_eq!(files.load(&mut file, bytes.len()).unwrap(), bytes);
        let digest = format!("{:x}", Sha256::digest(bytes));
        assert_eq!(file.sha256.as_ref(), Some(&digest));
        assert_eq!(pinned.load(&mut file, usize::MAX).unwrap(), bytes);

        file.file = "Cargo.toml".into();
        for folder in [&mut files, &mut pinned] {
            assert_eq!(
                folder.load(&mut file, usize::MAX).unwrap_err(),
                "Cargo.toml 的 SHA-256 与声明不符"
            );
            assert_eq!(file.sha256.as_ref(), Some(&digest));
        }
    }

    #[test]
    fn resolving_a_file_never_makes_it_a_directory() {
        for first in [false, true] {
            let mut files = Files::new(Path::new("."), false).unwrap();
            if first {
                files.load(&mut source("Cargo.toml"), 8192).unwrap();
            }
            for bad in ["Cargo.toml/", "Cargo.toml/."] {
                assert!(files.load(&mut source(bad), 8192).is_err(), "{bad}");
            }
            files.load(&mut source("Cargo.toml"), 8192).unwrap();
        }
    }

    #[test]
    fn only_relative_file_names_are_accepted() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Files::new(root, false).unwrap();
        for path in [
            "",
            ".",
            "../Cargo.toml",
            "src/../Cargo.toml",
            env!("CARGO_MANIFEST_DIR"),
        ] {
            assert_eq!(
                files.load(&mut source(path), 1024).unwrap_err(),
                format!("需要相对文件路径 {path}")
            );
        }
        assert!(
            files
                .load(&mut source("src"), 1024)
                .unwrap_err()
                .starts_with("缺少文件")
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_cannot_escape_the_root() -> std::io::Result<()> {
        use std::{fs, os::unix::fs::symlink, time::SystemTime};

        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("gwu-artifact-{}-{stamp}", std::process::id()));
        fs::create_dir(&root)?;
        symlink(Path::new(env!("CARGO_MANIFEST_DIR")), root.join("outside"))?;
        let mut files = Files::new(&root, false).unwrap();
        let result = files.load(&mut source("outside/Cargo.toml"), usize::MAX);
        fs::remove_file(root.join("outside"))?;
        fs::remove_dir(&root)?;
        assert_eq!(
            result.unwrap_err(),
            "文件不在本地实验目录内 outside/Cargo.toml"
        );
        Ok(())
    }
}
