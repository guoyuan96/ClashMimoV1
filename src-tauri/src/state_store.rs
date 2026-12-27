//! Durable JSON state persistence.
//!
//! Writes are same-directory + fsync + atomic rename. A previous valid state is
//! copied to `.bak`; corrupt primary data never overwrites the recovery copy.
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static SAVE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn save_atomic(dst: &Path, state: &Value) -> Result<(), String> {
    let parent = dst.parent().ok_or("状态文件路径没有父目录")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("创建状态目录失败：{}", e))?;
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("收紧状态目录权限失败：{}", e))?;
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("序列化状态失败：{}", e))?;
    let seq = SAVE_SEQ.fetch_add(1, Ordering::SeqCst);
    let tmp = dst.with_file_name(format!("state.json.tmp-{}-{}", std::process::id(), seq));
    let result = (|| -> std::io::Result<()> {
        use std::fs::OpenOptions;
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)] {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);

        // Preserve the last known-good primary. If it is corrupt, leave the
        // existing backup untouched so recovery cannot destroy its only copy.
        if let Ok(old) = std::fs::read(dst) {
            if serde_json::from_slice::<Value>(&old)
                .map(|v| v.is_object())
                .unwrap_or(false)
            {
                let bak = dst.with_extension("json.bak");
                let bak_tmp = dst.with_file_name(format!("state.json.bak.tmp-{}-{}", std::process::id(), seq));
                let mut backup_opts = OpenOptions::new();
                backup_opts.write(true).create_new(true);
                #[cfg(unix)] {
                    use std::os::unix::fs::OpenOptionsExt;
                    backup_opts.mode(0o600);
                }
                let mut backup = backup_opts.open(&bak_tmp)?;
                backup.write_all(&old)?;
                backup.sync_all()?;
                drop(backup);
                std::fs::rename(&bak_tmp, &bak)?;
                #[cfg(unix)] {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o600))?;
                }
            }
        }
        std::fs::rename(&tmp, dst)?;
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("保存状态文件失败：{}", error));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> std::path::PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("vcm-state-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn corrupt_primary_does_not_overwrite_valid_backup() {
        let dir = temp_dir();
        let dst = dir.join("state.json");
        let bak = dir.join("state.json.bak");
        std::fs::write(&dst, "{broken").unwrap();
        std::fs::write(&bak, r#"{"subscriptions":[{"url":"https://example.invalid"}]}"#).unwrap();
        save_atomic(&dst, &json!({"port": 45617})).unwrap();
        let backup: Value = serde_json::from_slice(&std::fs::read(&bak).unwrap()).unwrap();
        assert_eq!(backup["subscriptions"].as_array().unwrap().len(), 1);
        let primary: Value = serde_json::from_slice(&std::fs::read(&dst).unwrap()).unwrap();
        assert_eq!(primary["port"], 45617);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn valid_primary_becomes_backup_before_replace() {
        let dir = temp_dir();
        let dst = dir.join("state.json");
        std::fs::write(&dst, r#"{"port": 1000}"#).unwrap();
        save_atomic(&dst, &json!({"port": 2000})).unwrap();
        let backup: Value = serde_json::from_slice(&std::fs::read(dst.with_extension("json.bak")).unwrap()).unwrap();
        let primary: Value = serde_json::from_slice(&std::fs::read(&dst).unwrap()).unwrap();
        assert_eq!(backup["port"], 1000);
        assert_eq!(primary["port"], 2000);
        let _ = std::fs::remove_dir_all(dir);
    }
}
