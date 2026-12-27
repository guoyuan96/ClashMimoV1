//! Durable JSON state persistence.
//!
//! Writes are same-directory + fsync + atomic rename. A previous valid state is
//! copied to `.bak`; corrupt primary data never overwrites the recovery copy.
//!
//! 订阅 URL 落盘加密（2026-12-27 安全项）：内存 state 里是明文 url，
//! save_atomic 写盘前统一变换为 urlEnc（见 security.rs），所有写路径
//! （IPC 提交/候选提交/回滚/后台写盘）自动覆盖，不靠各调用点自觉。
//! 旧主文件复制成 .bak 前同样先加密，迁移后明文不留在备份里。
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
    // 落盘加密：变换失败整体报错，绝不退回明文写盘
    let disk_state = crate::security::encrypt_state_urls(state, parent)?;
    let bytes = serde_json::to_vec_pretty(&disk_state).map_err(|e| format!("序列化状态失败：{}", e))?;
    let seq = SAVE_SEQ.fetch_add(1, Ordering::SeqCst);
    let tmp = dst.with_file_name(format!("state.json.tmp-{}-{}", std::process::id(), seq));
    let result = (|| -> Result<(), String> {
        use std::fs::OpenOptions;
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)] {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);

        // Preserve the last known-good primary. If it is corrupt, leave the
        // existing backup untouched so recovery cannot destroy its only copy.
        if let Ok(old) = std::fs::read(dst) {
            if let Ok(old_state) = serde_json::from_slice::<Value>(&old) {
              if old_state.is_object() {
                // 旧文件可能是迁移前明文：进 .bak 前先加密，明文不留备份
                let old_disk = crate::security::encrypt_state_urls(&old_state, parent)?;
                let old = serde_json::to_vec_pretty(&old_disk)
                    .map_err(|e| format!("序列化备份状态失败：{}", e))?;
                let bak = dst.with_extension("json.bak");
                let bak_tmp = dst.with_file_name(format!("state.json.bak.tmp-{}-{}", std::process::id(), seq));
                let mut backup_opts = OpenOptions::new();
                backup_opts.write(true).create_new(true);
                #[cfg(unix)] {
                    use std::os::unix::fs::OpenOptionsExt;
                    backup_opts.mode(0o600);
                }
                let mut backup = backup_opts.open(&bak_tmp).map_err(|e| e.to_string())?;
                backup.write_all(&old).map_err(|e| e.to_string())?;
                backup.sync_all().map_err(|e| e.to_string())?;
                drop(backup);
                std::fs::rename(&bak_tmp, &bak).map_err(|e| e.to_string())?;
                #[cfg(unix)] {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o600))
                        .map_err(|e| e.to_string())?;
                }
              }
            }
        }
        std::fs::rename(&tmp, dst).map_err(|e| e.to_string())?;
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

/// 把某个 state 文件（如 state.json.bak）里的明文订阅 URL 原地加密迁移：
/// 解析 -> 变换 -> 同目录临时文件 0600 + fsync + 原子 rename。
/// 无明文返回 Ok(false) 不动文件；解析不了返回 Ok(false)（恢复逻辑另行处理，
/// 不在这里毁掉唯一备份）。主文件迁移走 load 时的正常写回，不用本函数。
pub fn scrub_plaintext_state_file(path: &Path) -> Result<bool, String> {
    let parent = path.parent().ok_or("状态文件路径没有父目录")?;
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(false) };
    let Ok(state) = serde_json::from_str::<Value>(&text) else { return Ok(false) };
    if !state.is_object() || !crate::security::has_plaintext_sub_url(&state) {
        return Ok(false);
    }
    let disk_state = crate::security::encrypt_state_urls(&state, parent)?;
    let bytes = serde_json::to_vec_pretty(&disk_state)
        .map_err(|e| format!("序列化状态失败：{}", e))?;
    let seq = SAVE_SEQ.fetch_add(1, Ordering::SeqCst);
    let tmp = path.with_file_name(format!("state-scrub.tmp-{}-{}", std::process::id(), seq));
    let write = (|| -> std::io::Result<()> {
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
        std::fs::rename(&tmp, path)?;
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if let Err(e) = write {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("加密迁移 {} 失败：{}", path.display(), e));
    }
    Ok(true)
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
    fn sub_url_encrypted_on_disk_and_in_backup() {
        // 旧明文主文件 + 新状态落盘：主文件与 .bak 都不得含明文 token
        let dir = temp_dir();
        let dst = dir.join("state.json");
        std::fs::write(&dst, r#"{"subscriptions":[{"id":"s1","url":"https://example.invalid/?token=SECRET"}]}"#).unwrap();
        let state = json!({"subscriptions": [{"id": "s1", "name": "甲",
            "url": "https://example.invalid/?token=SECRET", "raw": "proxies: []"}]});
        save_atomic(&dst, &state).unwrap();
        for f in [dst.clone(), dst.with_extension("json.bak")] {
            let text = std::fs::read_to_string(&f).unwrap();
            assert!(!text.contains("SECRET"), "{} 含明文 token", f.display());
            assert!(text.contains("urlEnc"), "{} 应为 urlEnc", f.display());
        }
        // 读回解密与内存一致
        let mut back: Value = serde_json::from_slice(&std::fs::read(&dst).unwrap()).unwrap();
        assert!(crate::security::decrypt_state_urls(&mut back, &dir).is_empty());
        assert_eq!(back["subscriptions"][0]["url"], "https://example.invalid/?token=SECRET");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scrub_plaintext_backup_in_place() {
        let dir = temp_dir();
        let bak = dir.join("state.json.bak");
        std::fs::write(&bak, r#"{"subscriptions":[{"id":"s1","url":"https://example.invalid/?token=SECRET"}]}"#).unwrap();
        assert!(scrub_plaintext_state_file(&bak).unwrap());
        let text = std::fs::read_to_string(&bak).unwrap();
        assert!(!text.contains("SECRET") && text.contains("urlEnc"));
        assert!(!scrub_plaintext_state_file(&bak).unwrap(), "已加密不再重复迁移");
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
