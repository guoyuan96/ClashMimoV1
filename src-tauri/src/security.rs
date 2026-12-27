//! 安全项：热更新界面签名校验 + 订阅 URL 落盘加密（2026-12-27）。
//!
//! 热更新：renderer-dist 必须带 hot-manifest.json（每个文件的 SHA-256 清单）
//! 与 hot-manifest.sig（对清单原文的 Ed25519 签名，base64）。公钥内置在本文件，
//! 私钥不在项目/应用内，只在开发者本机 `~/.clash-mimo-v1-hot-signing.pem`
//! （scripts/sign-hot-update.mjs 读取，0600）。验签或任一文件哈希不对，
//! 热更新服务器拒绝提供文件、窗口回打包界面（fail-closed）。
//! 注意：签名只证明「这份界面是持私钥的人签的」，不改变 IPC 分级授权——
//! 热更新 origin 仍然只许只读白名单（见 ipc.rs REMOTE_ALLOWED_CHANNELS）。
//!
//! 订阅加密：state.json 落盘时 subscriptions[].url 用 ChaCha20-Poly1305
//! 加密为 urlEnc（内存里仍是明文 url，现有代码不变）。密钥是数据目录下
//! state-key.bin（32 字节随机，0600）。它防的是 state.json 单独被拷走/
//! 同步/备份泄漏时 token 直接可见；同一用户账号下的进程仍能同时读到
//! 密钥文件与 state.json，这不是对本机同用户进程的隔离。密钥文件丢失时
//! urlEnc 解不开、原样保留在 state.json 里（不覆盖、不删除），把密钥文件
//! 放回数据目录即可恢复；订阅节点 raw 不受影响，照常可用。

use serde_json::Value;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 热更新 Ed25519 公钥（32 字节 hex）。私钥只在开发者本机，见文件头。
/// 轮换：scripts/sign-hot-update.mjs --init-key 生成新对，把新公钥 hex
/// 换到这里、重新打包、重新签名同步 renderer-dist；旧签名随即失效。
pub const HOT_UPDATE_PUBKEY_HEX: &str =
    "dbe88a4e98f57a45b87817b92090a900d123fa89ed3c02a4da8d80cc97745fb4";
pub const HOT_MANIFEST_NAME: &str = "hot-manifest.json";
pub const HOT_SIGNATURE_NAME: &str = "hot-manifest.sig";
pub const STATE_KEY_NAME: &str = "state-key.bin";
const URL_ENC_PREFIX: &str = "v1:";

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        out.push((val(b[i])? << 4) | val(b[i + 1])?);
        i += 2;
    }
    Some(out)
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let n = chunk.len();
        let v = ((chunk[0] as u32) << 16)
            | ((*chunk.get(1).unwrap_or(&0) as u32) << 8)
            | (*chunk.get(2).unwrap_or(&0) as u32);
        out.push(B64[(v >> 18) as usize & 63] as char);
        out.push(B64[(v >> 12) as usize & 63] as char);
        out.push(if n > 1 { B64[(v >> 6) as usize & 63] as char } else { '=' });
        out.push(if n > 2 { B64[v as usize & 63] as char } else { '=' });
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::with_capacity(s.len());
    for c in s.bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        vals.push(B64.iter().position(|&x| x == c)? as u8);
    }
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3 + 3);
    for chunk in vals.chunks(4) {
        let mut v: u32 = 0;
        for i in 0..4 {
            v = (v << 6) | (*chunk.get(i).unwrap_or(&0) as u32);
        }
        out.push((v >> 16) as u8);
        if chunk.len() > 2 {
            out.push((v >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(v as u8);
        }
    }
    Some(out)
}

// ---------- 热更新清单验签 ----------

#[derive(Debug, Clone)]
pub struct HotManifest {
    pub files: HashMap<String, String>,
}

fn valid_manifest_rel(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel.split('/').any(|p| p.is_empty() || p == "." || p == "..")
        && rel != HOT_MANIFEST_NAME
        && rel != HOT_SIGNATURE_NAME
}

/// 校验 renderer-dist 的签名清单并逐文件核对哈希。任何一步不对都 Err，
/// 调用方必须拒绝加载热更新界面、回打包界面。
pub fn verify_hot_dist(dist: &Path) -> Result<HotManifest, String> {
    verify_hot_dist_with_pubkey(dist, HOT_UPDATE_PUBKEY_HEX)
}

fn verify_hot_dist_with_pubkey(dist: &Path, pubkey_hex: &str) -> Result<HotManifest, String> {
    let manifest_path = dist.join(HOT_MANIFEST_NAME);
    let sig_path = dist.join(HOT_SIGNATURE_NAME);
    let manifest_bytes = std::fs::read(&manifest_path)
        .map_err(|_| format!("热更新界面缺少签名清单 {}，拒绝加载", HOT_MANIFEST_NAME))?;
    if manifest_bytes.len() > 1024 * 1024 {
        return Err("热更新签名清单过大，拒绝加载".into());
    }
    let sig_text = std::fs::read_to_string(&sig_path)
        .map_err(|_| format!("热更新界面缺少签名 {}，拒绝加载", HOT_SIGNATURE_NAME))?;
    let sig = b64_decode(sig_text.trim())
        .filter(|s| s.len() == 64)
        .ok_or("热更新签名格式不对，拒绝加载")?;
    let pubkey = hex_decode(pubkey_hex).filter(|k| k.len() == 32)
        .ok_or("内置热更新公钥损坏，拒绝加载")?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &pubkey)
        .verify(&manifest_bytes, &sig)
        .map_err(|_| "热更新界面签名校验失败（清单被改过或不是本应用签的），拒绝加载".to_string())?;
    let doc: Value = serde_json::from_slice(&manifest_bytes)
        .map_err(|_| "热更新签名清单不是合法 JSON，拒绝加载".to_string())?;
    if doc.get("version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("热更新签名清单版本不支持，拒绝加载".into());
    }
    let files_obj = doc.get("files").and_then(|v| v.as_object())
        .ok_or("热更新签名清单缺少 files，拒绝加载")?;
    if files_obj.is_empty() || files_obj.len() > 512 {
        return Err("热更新签名清单文件数异常，拒绝加载".into());
    }
    let mut files = HashMap::new();
    for (rel, hash) in files_obj {
        if !valid_manifest_rel(rel) {
            return Err(format!("热更新签名清单含非法路径 {}，拒绝加载", rel));
        }
        let hash = hash.as_str().filter(|h| h.len() == 64 && hex_decode(h).is_some())
            .ok_or("热更新签名清单哈希格式不对，拒绝加载")?;
        files.insert(rel.clone(), hash.to_ascii_lowercase());
    }
    if !files.contains_key("index.html") {
        return Err("热更新签名清单缺少 index.html，拒绝加载".into());
    }
    // 逐文件核对：清单签了但文件被换/被删，同样拒绝整份界面。
    let root = std::fs::canonicalize(dist)
        .map_err(|_| "热更新目录不存在，拒绝加载".to_string())?;
    for (rel, expected) in &files {
        let target = std::fs::canonicalize(dist.join(rel))
            .map_err(|_| format!("热更新文件 {} 缺失，拒绝加载", rel))?;
        if !target.starts_with(&root) {
            return Err(format!("热更新文件 {} 指向目录外，拒绝加载", rel));
        }
        let meta = std::fs::metadata(&target)
            .map_err(|_| format!("热更新文件 {} 读取失败，拒绝加载", rel))?;
        if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
            return Err(format!("热更新文件 {} 异常，拒绝加载", rel));
        }
        let bytes = std::fs::read(&target)
            .map_err(|_| format!("热更新文件 {} 读取失败，拒绝加载", rel))?;
        if sha256_hex(&bytes) != *expected {
            return Err(format!("热更新文件 {} 哈希与签名清单不一致，拒绝加载", rel));
        }
    }
    Ok(HotManifest { files })
}

impl HotManifest {
    /// 单个文件是否在签名清单内且哈希一致（服务器逐请求再核，防止启动后被换）。
    pub fn allows(&self, rel: &str, bytes: &[u8]) -> bool {
        self.files.get(rel).map(|h| sha256_hex(bytes) == *h).unwrap_or(false)
    }
}

// ---------- 订阅 URL 加密 ----------

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    use ring::rand::SecureRandom;
    let mut buf = [0u8; N];
    ring::rand::SystemRandom::new().fill(&mut buf)
        .map_err(|_| "系统随机源失败".to_string())?;
    Ok(buf)
}

#[cfg(unix)]
fn chmod_600(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}
#[cfg(not(unix))]
fn chmod_600(_path: &Path) {}

pub fn state_key_path(dir: &Path) -> PathBuf {
    dir.join(STATE_KEY_NAME)
}

/// 只读已有密钥（解密用）：不存在/损坏返回 None，绝不新建一把假装能解。
pub fn load_state_key(dir: &Path) -> Option<[u8; 32]> {
    let bytes = std::fs::read(state_key_path(dir)).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    chmod_600(&state_key_path(dir));
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Some(key)
}

/// 加密落盘用：没有密钥就生成一把（0600、fsync）。生成失败必须报错，
/// 不能退回明文写盘。
pub fn load_or_create_state_key(dir: &Path) -> Result<[u8; 32], String> {
    if let Some(key) = load_state_key(dir) {
        return Ok(key);
    }
    let path = state_key_path(dir);
    if path.exists() {
        return Err(format!(
            "{} 存在但不是 32 字节密钥文件，已拒绝覆盖（订阅 URL 未写盘，请检查该文件）",
            path.display()
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("创建数据目录失败：{}", e))?;
    let key = random_bytes::<32>()?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(&path) {
        Ok(mut f) => {
            f.write_all(&key).and_then(|_| f.sync_all())
                .map_err(|e| format!("写密钥文件 {} 失败：{}", path.display(), e))?;
            chmod_600(&path);
            Ok(key)
        }
        // 并发首写：另一处刚建好，读它，不覆盖
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => load_state_key(dir)
            .ok_or_else(|| format!("密钥文件 {} 刚被创建但读不出", path.display())),
        Err(e) => Err(format!("创建密钥文件 {} 失败：{}", path.display(), e)),
    }
}

fn aead_key(key: &[u8; 32]) -> ring::aead::LessSafeKey {
    ring::aead::LessSafeKey::new(
        ring::aead::UnboundKey::new(&ring::aead::CHACHA20_POLY1305, key)
            .expect("32 字节密钥必然合法"),
    )
}

fn sub_aad(sub: &Value) -> Vec<u8> {
    let id = sub.get("id").and_then(|v| v.as_str()).unwrap_or("");
    format!("clash-mimo-v1-sub-url:{}", id).into_bytes()
}

fn encrypt_url(key: &[u8; 32], sub: &Value, url: &str) -> Result<String, String> {
    let nonce = random_bytes::<12>()?;
    let mut buf = url.as_bytes().to_vec();
    aead_key(key)
        .seal_in_place_append_tag(
            ring::aead::Nonce::assume_unique_for_key(nonce),
            ring::aead::Aad::from(sub_aad(sub)),
            &mut buf,
        )
        .map_err(|_| "订阅 URL 加密失败".to_string())?;
    let mut packed = nonce.to_vec();
    packed.extend_from_slice(&buf);
    Ok(format!("{}{}", URL_ENC_PREFIX, b64_encode(&packed)))
}

fn decrypt_url(key: &[u8; 32], sub: &Value, enc: &str) -> Option<String> {
    let packed = b64_decode(enc.strip_prefix(URL_ENC_PREFIX)?)?;
    if packed.len() < 12 + 16 {
        return None;
    }
    let (nonce, ct) = packed.split_at(12);
    let mut nonce_arr = [0u8; 12];
    nonce_arr.copy_from_slice(nonce);
    let mut buf = ct.to_vec();
    let plain = aead_key(key)
        .open_in_place(
            ring::aead::Nonce::assume_unique_for_key(nonce_arr),
            ring::aead::Aad::from(sub_aad(sub)),
            &mut buf,
        )
        .ok()?;
    String::from_utf8(plain.to_vec()).ok()
}

fn subscriptions_mut(state: &mut Value) -> Option<&mut Vec<Value>> {
    state.get_mut("subscriptions").and_then(|v| v.as_array_mut())
}

pub fn has_plaintext_sub_url(state: &Value) -> bool {
    state.get("subscriptions").and_then(|v| v.as_array())
        .map(|list| list.iter().any(|s| {
            s.get("url").and_then(|v| v.as_str()).map(|u| !u.is_empty()).unwrap_or(false)
        }))
        .unwrap_or(false)
}

/// 落盘前变换（克隆一份）：subscriptions[].url 明文 → urlEnc 并删 url。
/// 只有 urlEnc 的订阅原样保留（密钥丢失时不丢数据）。加密失败整体报错，
/// 调用方不得退回明文写盘。无明文 URL 时原样返回、不生成密钥文件。
pub fn encrypt_state_urls(state: &Value, dir: &Path) -> Result<Value, String> {
    if !has_plaintext_sub_url(state) {
        return Ok(state.clone());
    }
    let key = load_or_create_state_key(dir)?;
    let mut out = state.clone();
    if let Some(list) = subscriptions_mut(&mut out) {
        for sub in list.iter_mut() {
            let url = sub.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if url.is_empty() {
                if let Some(o) = sub.as_object_mut() {
                    o.remove("url");
                }
                continue;
            }
            let enc = encrypt_url(&key, sub, &url)?;
            if let Some(o) = sub.as_object_mut() {
                o.insert("urlEnc".into(), Value::String(enc));
                o.remove("url");
            }
        }
    }
    Ok(out)
}

/// 读盘后变换（原地）：urlEnc → 内存明文 url 并删 urlEnc。解不开的
/// （密钥缺失/损坏/密文被改）保留 urlEnc 并返回逐条错误，绝不删数据、
/// 绝不拿空 URL 冒充。旧明文 url 原样保留，由下一次落盘自动加密迁移。
pub fn decrypt_state_urls(state: &mut Value, dir: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let has_enc = state.get("subscriptions").and_then(|v| v.as_array())
        .map(|list| list.iter().any(|s| s.get("urlEnc").and_then(|v| v.as_str()).is_some()))
        .unwrap_or(false);
    if !has_enc {
        return errors;
    }
    let key = load_state_key(dir);
    if let Some(list) = subscriptions_mut(state) {
        for sub in list.iter_mut() {
            let Some(enc) = sub.get("urlEnc").and_then(|v| v.as_str()).map(|s| s.to_string()) else {
                continue;
            };
            let name = sub.get("name").and_then(|v| v.as_str()).unwrap_or("订阅").to_string();
            match key.as_ref().and_then(|k| decrypt_url(k, sub, &enc)) {
                Some(url) => {
                    if let Some(o) = sub.as_object_mut() {
                        o.insert("url".into(), Value::String(url));
                        o.remove("urlEnc");
                    }
                }
                None => errors.push(format!(
                    "订阅「{}」的加密链接解不开（数据目录 {} 缺失或与 state.json 不配对），已保留密文未删除；把原密钥文件放回后重启即可恢复，节点数据不受影响",
                    name, STATE_KEY_NAME
                )),
            }
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("vcm-sec-{}-{}-{}", tag, std::process::id(), n));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn b64_and_hex_roundtrip() {
        for data in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0u8, 255, 16, 99][..]] {
            assert_eq!(b64_decode(&b64_encode(data)).unwrap(), data);
        }
        assert_eq!(hex_decode("00ff10").unwrap(), vec![0, 255, 16]);
        assert!(hex_decode("0").is_none());
        assert!(b64_decode("!!!").is_none());
    }

    #[test]
    fn sub_url_encrypt_decrypt_and_legacy_migration() {
        let dir = temp_dir("url");
        let state = json!({"subscriptions": [
            {"id": "s1", "name": "甲", "url": "https://example.invalid/sub?token=SECRET", "raw": "proxies: []"},
            {"id": "s2", "name": "乙", "raw": "proxies: []"}
        ]});
        let disk = encrypt_state_urls(&state, &dir).unwrap();
        let text = serde_json::to_string(&disk).unwrap();
        assert!(!text.contains("SECRET"), "落盘不得含明文 token: {}", text);
        assert!(disk["subscriptions"][0].get("url").is_none());
        assert!(disk["subscriptions"][0]["urlEnc"].as_str().unwrap().starts_with("v1:"));
        // 密钥文件 0600
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(state_key_path(&dir)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // 读回解密
        let mut back = disk.clone();
        assert!(decrypt_state_urls(&mut back, &dir).is_empty());
        assert_eq!(back["subscriptions"][0]["url"], "https://example.invalid/sub?token=SECRET");
        assert!(back["subscriptions"][0].get("urlEnc").is_none());
        // 再次落盘（内存明文）仍加密，不回明文
        let disk2 = encrypt_state_urls(&back, &dir).unwrap();
        assert!(!serde_json::to_string(&disk2).unwrap().contains("SECRET"));
        // 旧明文读入：decrypt 不动它，下一次 encrypt 迁移
        let mut legacy = state.clone();
        assert!(decrypt_state_urls(&mut legacy, &dir).is_empty());
        assert_eq!(legacy["subscriptions"][0]["url"], "https://example.invalid/sub?token=SECRET");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sub_url_wrong_or_missing_key_keeps_ciphertext() {
        let dir = temp_dir("key");
        let state = json!({"subscriptions": [{"id": "s1", "name": "甲", "url": "https://example.invalid/?token=SECRET"}]});
        let disk = encrypt_state_urls(&state, &dir).unwrap();
        // 密钥丢失：报错、保留 urlEnc、不造空 url
        std::fs::remove_file(state_key_path(&dir)).unwrap();
        let mut back = disk.clone();
        let errs = decrypt_state_urls(&mut back, &dir);
        assert_eq!(errs.len(), 1);
        assert!(back["subscriptions"][0].get("url").is_none());
        assert!(back["subscriptions"][0].get("urlEnc").is_some());
        // 密文被改：同样保留并报错
        let dir2 = temp_dir("tamper");
        let disk2 = encrypt_state_urls(&state, &dir2).unwrap();
        let mut tampered = disk2.clone();
        let enc = tampered["subscriptions"][0]["urlEnc"].as_str().unwrap().to_string();
        // 翻转密文字节再编码：改 Base64 末尾字符可能只动填充位，解码后不变
        let mut packed = b64_decode(enc.strip_prefix(URL_ENC_PREFIX).unwrap()).unwrap();
        let mid = packed.len() / 2;
        packed[mid] ^= 0xFF;
        tampered["subscriptions"][0]["urlEnc"] =
            json!(format!("{}{}", URL_ENC_PREFIX, b64_encode(&packed)));
        let errs = decrypt_state_urls(&mut tampered, &dir2);
        assert_eq!(errs.len(), 1);
        assert!(tampered["subscriptions"][0].get("url").is_none());
        // 无明文 URL 不生成密钥文件（事务记录等无关写盘不产生密钥）
        let dir3 = temp_dir("nokey");
        let _ = encrypt_state_urls(&json!({"port": 47617}), &dir3).unwrap();
        assert!(!state_key_path(&dir3).exists());
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(dir2);
        let _ = std::fs::remove_dir_all(dir3);
    }

    // RFC 8032 测试向量 1：空消息签名，验 ring Ed25519 路径与清单格式
    #[test]
    fn hot_manifest_verify_accepts_signed_and_rejects_tampered() {
        // 用 Node 同款方式无法在单测里签（无私钥生成 API 暴露），改用
        // ring Ed25519KeyPair 生成临时对，验证 verify 逻辑本身；
        // 内置公钥与 scripts/sign-hot-update.mjs 的配对由 Node 契约测试核对。
        use ring::signature::KeyPair;
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_hex = hex_encode(pair.public_key().as_ref());

        let dir = temp_dir("hot");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>hi</html>").unwrap();
        std::fs::write(dir.join("assets/app.js"), "console.log(1)").unwrap();
        let manifest = json!({"version": 1, "files": {
            "index.html": sha256_hex(b"<html>hi</html>"),
            "assets/app.js": sha256_hex(b"console.log(1)")
        }});
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        std::fs::write(dir.join(HOT_MANIFEST_NAME), &manifest_bytes).unwrap();
        std::fs::write(dir.join(HOT_SIGNATURE_NAME),
            b64_encode(pair.sign(&manifest_bytes).as_ref())).unwrap();

        let m = verify_hot_dist_with_pubkey(&dir, &pub_hex).unwrap();
        assert!(m.allows("index.html", b"<html>hi</html>"));
        assert!(!m.allows("index.html", b"<html>evil</html>"));
        assert!(!m.allows("assets/evil.js", b"x"));

        // 文件被换：哈希不一致拒绝
        std::fs::write(dir.join("assets/app.js"), "evil()").unwrap();
        assert!(verify_hot_dist_with_pubkey(&dir, &pub_hex).is_err());
        std::fs::write(dir.join("assets/app.js"), "console.log(1)").unwrap();
        // 清单被改：签名失效拒绝
        std::fs::write(dir.join(HOT_MANIFEST_NAME), b"{\"version\":1,\"files\":{}}").unwrap();
        assert!(verify_hot_dist_with_pubkey(&dir, &pub_hex).is_err());
        // 无清单/无签名拒绝（旧版未签名热更新）
        std::fs::remove_file(dir.join(HOT_MANIFEST_NAME)).unwrap();
        std::fs::remove_file(dir.join(HOT_SIGNATURE_NAME)).unwrap();
        assert!(verify_hot_dist_with_pubkey(&dir, &pub_hex).is_err());
        // 换一把公钥（不是签名者）拒绝
        std::fs::write(dir.join(HOT_MANIFEST_NAME), &manifest_bytes).unwrap();
        std::fs::write(dir.join(HOT_SIGNATURE_NAME),
            b64_encode(pair.sign(&manifest_bytes).as_ref())).unwrap();
        assert!(verify_hot_dist_with_pubkey(&dir, HOT_UPDATE_PUBKEY_HEX).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
