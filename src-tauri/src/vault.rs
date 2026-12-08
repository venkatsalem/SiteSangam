use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use rand::RngCore;
use scrypt::{scrypt, Params};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;
use zeroize::Zeroize;

use crate::state::{resolve_app_data_dir, write_file_atomic};
use crate::types::{VaultEntry, VaultEntryInput, VaultResult, VaultStatus};

const FORMAT: &str = "sitesangam-vault";
const VERSION: u32 = 1;
const KEY_LEN: usize = 32;
const DEFAULT_N: u32 = 1 << 17;
const DEFAULT_R: u32 = 8;
const DEFAULT_P: u32 = 1;
const AUTO_LOCK_MINUTES: u32 = 5;
const CLIPBOARD_CLEAR_MS: u64 = 30_000;
const MIN_MASTER_LENGTH: usize = 6;
const VAULT_FILE_NAME: &str = "vault.ssvault";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KdfParams {
    name: String,
    #[serde(rename = "N")]
    n: u32,
    r: u32,
    p: u32,
}

impl KdfParams {
    fn default_scrypt() -> Self {
        Self {
            name: "scrypt".to_owned(),
            n: DEFAULT_N,
            r: DEFAULT_R,
            p: DEFAULT_P,
        }
    }
}

#[derive(Serialize)]
struct HeaderAad<'a> {
    format: &'a str,
    version: u32,
    kdf: &'a KdfParams,
    salt: &'a str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultFile {
    format: String,
    version: u32,
    kdf: KdfParams,
    salt: String,
    iv: String,
    tag: String,
    ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultPlain {
    entries: Vec<VaultEntry>,
}

struct UnlockedState {
    key: [u8; KEY_LEN],
    salt: Vec<u8>,
    kdf: KdfParams,
    entries: Vec<VaultEntry>,
    last_activity: Instant,
}

impl Drop for UnlockedState {
    fn drop(&mut self) {
        self.key.zeroize();
        self.salt.zeroize();
        for e in &mut self.entries {
            e.username.zeroize();
            e.password.zeroize();
            e.notes.zeroize();
        }
    }
}

struct InnerVault {
    unlocked: Option<UnlockedState>,
    clipboard_secret: Option<String>,
    clipboard_gen: u64,
    idle_gen: u64,
}

#[derive(Clone)]
pub struct VaultManager {
    inner: Arc<Mutex<InnerVault>>,
}

impl VaultManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(InnerVault {
                unlocked: None,
                clipboard_secret: None,
                clipboard_gen: 0,
                idle_gen: 0,
            })),
        }
    }

    pub fn lock_with_reason(&self, app: &AppHandle, reason: &str) {
        let was_unlocked = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let had = guard.unlocked.take().is_some();
            guard.idle_gen = guard.idle_gen.wrapping_add(1);
            clear_copied_secret_locked(&mut guard);
            had
        };
        if was_unlocked {
            let _ = app.emit("vault-locked", reason.to_owned());
        }
    }

    pub fn get_entry_credentials(&self, entry_id: &str) -> Result<(String, String), String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut u) = guard.unlocked else {
            return Err("The vault is locked.".to_owned());
        };
        u.last_activity = Instant::now();
        let entry = u
            .entries
            .iter()
            .find(|e| e.id == entry_id)
            .ok_or_else(|| "That entry no longer exists.".to_owned())?;
        Ok((entry.username.clone(), entry.password.clone()))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn vault_path(app: &AppHandle) -> PathBuf {
    resolve_app_data_dir(app).join(VAULT_FILE_NAME)
}

fn derive_key(password: &str, salt: &[u8], kdf: &KdfParams) -> Result<[u8; KEY_LEN], String> {
    if kdf.name != "scrypt"
        || kdf.n < (1 << 14)
        || kdf.n > (1 << 20)
        || !kdf.n.is_power_of_two()
        || kdf.r < 1
        || kdf.r > 16
        || kdf.p < 1
        || kdf.p > 4
    {
        return Err("The vault file is not in a format this version understands.".to_owned());
    }
    let log_n = kdf.n.trailing_zeros() as u8;
    let params = Params::new(log_n, kdf.r, kdf.p, KEY_LEN)
        .map_err(|_| "The vault file is not in a format this version understands.".to_owned())?;
    let mut normalized = password.nfc().collect::<String>();
    let mut key = [0u8; KEY_LEN];
    let res = scrypt(normalized.as_bytes(), salt, &params, &mut key);
    normalized.zeroize();
    res.map_err(|_| "Key derivation failed.".to_owned())?;
    Ok(key)
}

fn header_aad(kdf: &KdfParams, salt_b64: &str) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&HeaderAad {
        format: FORMAT,
        version: VERSION,
        kdf,
        salt: salt_b64,
    })
    .map_err(|_| "Failed to serialize vault header.".to_owned())
}

fn seal_vault(
    plain: &VaultPlain,
    key_bytes: &[u8; KEY_LEN],
    salt: &[u8],
    kdf: &KdfParams,
) -> Result<VaultFile, String> {
    let salt_b64 = BASE64.encode(salt);
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let aad = header_aad(kdf, &salt_b64)?;
    let mut plain_json =
        serde_json::to_vec(plain).map_err(|_| "Failed to serialize vault contents.".to_owned())?;

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key_bytes));
    let sealed = cipher
        .encrypt(
            Nonce::from_slice(&iv),
            Payload {
                msg: &plain_json,
                aad: &aad,
            },
        )
        .map_err(|_| "Failed to encrypt vault.".to_owned());
    plain_json.zeroize();
    let sealed = sealed?;

    let split = sealed
        .len()
        .checked_sub(16)
        .ok_or_else(|| "Encrypted payload malformed.".to_owned())?;
    Ok(VaultFile {
        format: FORMAT.to_owned(),
        version: VERSION,
        kdf: kdf.clone(),
        salt: salt_b64,
        iv: BASE64.encode(iv),
        tag: BASE64.encode(&sealed[split..]),
        ciphertext: BASE64.encode(&sealed[..split]),
    })
}

fn read_vault_file(path: &Path) -> Result<VaultFile, String> {
    let raw =
        fs::read_to_string(path).map_err(|_| "The vault file could not be read.".to_owned())?;
    let parsed: VaultFile =
        serde_json::from_str(&raw).map_err(|_| "The vault file could not be read.".to_owned())?;
    let k = &parsed.kdf;
    let valid = parsed.format == FORMAT
        && parsed.version == VERSION
        && k.name == "scrypt"
        && k.n >= (1 << 14)
        && k.n <= (1 << 20)
        && k.n.is_power_of_two()
        && k.r >= 1
        && k.r <= 16
        && k.p >= 1
        && k.p <= 4
        && !parsed.salt.is_empty()
        && !parsed.iv.is_empty()
        && !parsed.tag.is_empty();
    if !valid {
        return Err("The vault file is not in a format this version understands.".to_owned());
    }
    Ok(parsed)
}

fn open_vault_file(file: &VaultFile, password: &str) -> Result<UnlockedState, String> {
    let salt = BASE64
        .decode(&file.salt)
        .map_err(|_| "Wrong master password (or the vault file is damaged).".to_owned())?;
    let iv = BASE64
        .decode(&file.iv)
        .map_err(|_| "Wrong master password (or the vault file is damaged).".to_owned())?;
    let tag = BASE64
        .decode(&file.tag)
        .map_err(|_| "Wrong master password (or the vault file is damaged).".to_owned())?;
    let ct = BASE64
        .decode(&file.ciphertext)
        .map_err(|_| "Wrong master password (or the vault file is damaged).".to_owned())?;
    if iv.len() != 12 || tag.len() != 16 {
        return Err("Wrong master password (or the vault file is damaged).".to_owned());
    }

    let mut key = derive_key(password, &salt, &file.kdf)?;
    let aad = header_aad(&file.kdf, &file.salt)?;
    let mut combined = Vec::with_capacity(ct.len() + tag.len());
    combined.extend_from_slice(&ct);
    combined.extend_from_slice(&tag);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let decrypted = cipher.decrypt(
        Nonce::from_slice(&iv),
        Payload {
            msg: &combined,
            aad: &aad,
        },
    );

    let mut plain_bytes = match decrypted {
        Ok(bytes) => bytes,
        Err(_) => {
            key.zeroize();
            return Err("Wrong master password (or the vault file is damaged).".to_owned());
        }
    };

    let parsed: Result<VaultPlain, _> = serde_json::from_slice(&plain_bytes);
    plain_bytes.zeroize();

    match parsed {
        Ok(data) => Ok(UnlockedState {
            key,
            salt,
            kdf: file.kdf.clone(),
            entries: data.entries,
            last_activity: Instant::now(),
        }),
        Err(_) => {
            key.zeroize();
            Err("Wrong master password (or the vault file is damaged).".to_owned())
        }
    }
}

fn persist_unlocked(path: &Path, state: &UnlockedState) -> Result<(), String> {
    let sealed = seal_vault(
        &VaultPlain {
            entries: state.entries.clone(),
        },
        &state.key,
        &state.salt,
        &state.kdf,
    )?;
    let json = serde_json::to_vec(&sealed).map_err(|_| "Failed to serialize vault.".to_owned())?;
    write_file_atomic(path, &json)
}

fn sorted_entries(entries: &[VaultEntry]) -> Vec<VaultEntry> {
    let mut cloned = entries.to_vec();
    cloned.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.title.cmp(&b.title))
    });
    cloned
}

fn normalize_domain_pattern(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = url::Url::parse(&trimmed) {
        if let Some(host) = parsed.host_str() {
            return Some(host.trim_start_matches("www.").to_owned());
        }
    }
    let no_path = trimmed.split('/').next().unwrap_or(&trimmed);
    let no_port = no_path.split(':').next().unwrap_or(no_path);
    let cleaned = no_port.trim_start_matches("www.");
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_owned())
    }
}

#[cfg(test)]
pub fn domain_matches_host(pattern: &str, host: &str) -> bool {
    let p = pattern.trim().to_lowercase();
    let h = host.trim().to_lowercase();
    let h_clean = h.trim_start_matches("www.");
    let p_clean = p.trim_start_matches("www.");
    if p_clean.is_empty() || h_clean.is_empty() {
        return false;
    }
    h_clean == p_clean || h_clean.ends_with(&format!(".{}", p_clean))
}

fn clean_entry_input(input: VaultEntryInput) -> Result<VaultEntryInput, String> {
    let title: String = input.title.trim().chars().take(500).collect();
    if title.is_empty() {
        return Err("A title is required.".to_owned());
    }
    let domains: Vec<String> = input
        .domains
        .iter()
        .filter_map(|d| normalize_domain_pattern(d))
        .collect();
    Ok(VaultEntryInput {
        title,
        username: input.username.trim().chars().take(500).collect(),
        password: input.password.chars().take(10_000).collect(),
        domains,
        notes: input.notes.chars().take(100_000).collect(),
    })
}

fn check_master_length(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_MASTER_LENGTH {
        return Err(format!(
            "The master password must be at least {} characters.",
            MIN_MASTER_LENGTH
        ));
    }
    Ok(())
}

fn schedule_idle_lock(manager: &VaultManager, app: &AppHandle, gen_id: u64) {
    let manager_clone = manager.clone();
    let app_clone = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(u64::from(AUTO_LOCK_MINUTES) * 60));
        let should_lock = {
            let guard = manager_clone.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.unlocked.is_some() && guard.idle_gen == gen_id
        };
        if should_lock {
            manager_clone.lock_with_reason(&app_clone, "idle");
        }
    });
}

fn clear_copied_secret_locked(inner: &mut InnerVault) {
    inner.clipboard_gen = inner.clipboard_gen.wrapping_add(1);
    if let Some(secret) = inner.clipboard_secret.take() {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if let Ok(current) = cb.get_text() {
                if current == secret {
                    let _ = cb.clear();
                }
            }
        }
    }
}

#[tauri::command]
pub fn vault_status(app: AppHandle, state: State<'_, VaultManager>) -> VaultStatus {
    let path = vault_path(&app);
    let unlocked = state
        .inner
        .lock()
        .map(|g| g.unlocked.is_some())
        .unwrap_or(false);
    VaultStatus {
        exists: path.is_file(),
        unlocked,
        auto_lock_minutes: AUTO_LOCK_MINUTES,
    }
}

#[tauri::command]
pub async fn vault_create(
    app: AppHandle,
    state: State<'_, VaultManager>,
    master_password: String,
) -> Result<VaultResult, String> {
    if let Err(e) = check_master_length(&master_password) {
        return Ok(VaultResult::err(e));
    }
    let path = vault_path(&app);
    if path.exists() {
        return Ok(VaultResult::err("A vault already exists."));
    }

    let derived = tauri::async_runtime::spawn_blocking(move || {
        let mut salt = vec![0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let kdf = KdfParams::default_scrypt();
        let key = derive_key(&master_password, &salt, &kdf)?;
        let unlocked = UnlockedState {
            key,
            salt,
            kdf,
            entries: Vec::new(),
            last_activity: Instant::now(),
        };
        if persist_unlocked(&path, &unlocked).is_err() {
            return Err("The vault operation failed.".to_owned());
        }
        Ok(unlocked)
    })
    .await
    .map_err(|_| "Vault task failed.".to_owned())?;

    let unlocked = match derived {
        Ok(u) => u,
        Err(e) => return Ok(VaultResult::err(e)),
    };

    let gen_id = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.unlocked = Some(unlocked);
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        guard.idle_gen
    };
    schedule_idle_lock(&state, &app, gen_id);
    Ok(VaultResult::ok(Vec::new()))
}

#[tauri::command]
pub async fn vault_unlock(
    app: AppHandle,
    state: State<'_, VaultManager>,
    master_password: String,
) -> Result<VaultResult, String> {
    {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.unlocked = None;
    }

    let path = vault_path(&app);
    let opened = tauri::async_runtime::spawn_blocking(move || {
        let file = read_vault_file(&path)?;
        open_vault_file(&file, &master_password)
    })
    .await
    .map_err(|_| "Vault task failed.".to_owned())?;

    let unlocked = match opened {
        Ok(u) => u,
        Err(e) => return Ok(VaultResult::err(e)),
    };
    let entries = sorted_entries(&unlocked.entries);

    let gen_id = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.unlocked = Some(unlocked);
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        guard.idle_gen
    };
    schedule_idle_lock(&state, &app, gen_id);
    Ok(VaultResult::ok(entries))
}

#[tauri::command]
pub fn vault_lock(app: AppHandle, state: State<'_, VaultManager>) {
    state.lock_with_reason(&app, "user");
}

#[tauri::command]
pub fn vault_list(app: AppHandle, state: State<'_, VaultManager>) -> VaultResult {
    let (res, next_gen) = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut u) = guard.unlocked else {
            return VaultResult::err("The vault is locked.");
        };
        u.last_activity = Instant::now();
        let list = sorted_entries(&u.entries);
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        (VaultResult::ok(list), guard.idle_gen)
    };
    schedule_idle_lock(&state, &app, next_gen);
    res
}

#[tauri::command]
pub fn vault_add(
    app: AppHandle,
    state: State<'_, VaultManager>,
    entry: VaultEntryInput,
) -> VaultResult {
    let fields = match clean_entry_input(entry) {
        Ok(f) => f,
        Err(e) => return VaultResult::err(e),
    };
    let path = vault_path(&app);
    let now = now_ms();
    let new_entry = VaultEntry {
        id: Uuid::new_v4().to_string(),
        title: fields.title,
        username: fields.username,
        password: fields.password,
        domains: fields.domains,
        notes: fields.notes,
        created_ms: now,
        updated_ms: now,
    };

    let (entries, next_gen) = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut u) = guard.unlocked else {
            return VaultResult::err("The vault is locked.");
        };
        u.entries.push(new_entry);
        if persist_unlocked(&path, u).is_err() {
            u.entries.pop();
            return VaultResult::err("The vault operation failed.");
        }
        u.last_activity = Instant::now();
        let sorted = sorted_entries(&u.entries);
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        (sorted, guard.idle_gen)
    };
    schedule_idle_lock(&state, &app, next_gen);
    VaultResult::ok(entries)
}

#[tauri::command]
pub fn vault_update(
    app: AppHandle,
    state: State<'_, VaultManager>,
    id: String,
    entry: VaultEntryInput,
) -> VaultResult {
    let fields = match clean_entry_input(entry) {
        Ok(f) => f,
        Err(e) => return VaultResult::err(e),
    };
    let path = vault_path(&app);

    let (entries, next_gen) = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut u) = guard.unlocked else {
            return VaultResult::err("The vault is locked.");
        };
        let Some(idx) = u.entries.iter().position(|x| x.id == id) else {
            return VaultResult::err("That entry no longer exists.");
        };
        let backup = u.entries[idx].clone();
        u.entries[idx].title = fields.title;
        u.entries[idx].username = fields.username;
        u.entries[idx].password = fields.password;
        u.entries[idx].domains = fields.domains;
        u.entries[idx].notes = fields.notes;
        u.entries[idx].updated_ms = now_ms();

        if persist_unlocked(&path, u).is_err() {
            u.entries[idx] = backup;
            return VaultResult::err("The vault operation failed.");
        }
        u.last_activity = Instant::now();
        let sorted = sorted_entries(&u.entries);
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        (sorted, guard.idle_gen)
    };
    schedule_idle_lock(&state, &app, next_gen);
    VaultResult::ok(entries)
}

#[tauri::command]
pub fn vault_remove(app: AppHandle, state: State<'_, VaultManager>, id: String) -> VaultResult {
    let path = vault_path(&app);

    let (entries, next_gen) = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut u) = guard.unlocked else {
            return VaultResult::err("The vault is locked.");
        };
        let prev = u.entries.clone();
        u.entries.retain(|x| x.id != id);
        if persist_unlocked(&path, u).is_err() {
            u.entries = prev;
            return VaultResult::err("The vault operation failed.");
        }
        u.last_activity = Instant::now();
        let sorted = sorted_entries(&u.entries);
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        (sorted, guard.idle_gen)
    };
    schedule_idle_lock(&state, &app, next_gen);
    VaultResult::ok(entries)
}

#[tauri::command]
pub async fn vault_change_master(
    app: AppHandle,
    state: State<'_, VaultManager>,
    current: String,
    next: String,
) -> Result<VaultResult, String> {
    if let Err(e) = check_master_length(&next) {
        return Ok(VaultResult::err(e));
    }
    let path = vault_path(&app);

    let derived = tauri::async_runtime::spawn_blocking(move || {
        let file = read_vault_file(&path)?;
        let _verified = open_vault_file(&file, &current)?;
        let mut salt = vec![0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let kdf = KdfParams::default_scrypt();
        let key = derive_key(&next, &salt, &kdf)?;
        Ok::<_, String>((key, salt, kdf))
    })
    .await
    .map_err(|_| "Vault task failed.".to_owned())?;

    let (key, salt, kdf) = match derived {
        Ok(vals) => vals,
        Err(e) => return Ok(VaultResult::err(e)),
    };

    let path = vault_path(&app);
    let (entries, next_gen) = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref u) = guard.unlocked else {
            return Ok(VaultResult::err("The vault is locked."));
        };
        let replaced = UnlockedState {
            key,
            salt,
            kdf,
            entries: u.entries.clone(),
            last_activity: Instant::now(),
        };
        if persist_unlocked(&path, &replaced).is_err() {
            return Ok(VaultResult::err("The vault operation failed."));
        }
        let sorted = sorted_entries(&replaced.entries);
        guard.unlocked = Some(replaced);
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        (sorted, guard.idle_gen)
    };
    schedule_idle_lock(&state, &app, next_gen);
    Ok(VaultResult::ok(entries))
}

#[tauri::command]
pub fn vault_copy_secret(state: State<'_, VaultManager>, text: String) {
    let gen_id = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        clear_copied_secret_locked(&mut guard);
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.clone());
        }
        guard.clipboard_secret = Some(text);
        guard.clipboard_gen
    };

    let inner_clone = state.inner.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(CLIPBOARD_CLEAR_MS));
        let mut guard = inner_clone.lock().unwrap_or_else(|e| e.into_inner());
        if guard.clipboard_gen == gen_id {
            clear_copied_secret_locked(&mut guard);
        }
    });
}

#[tauri::command]
pub fn vault_touch(app: AppHandle, state: State<'_, VaultManager>) {
    let next_gen = {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut u) = guard.unlocked else {
            return;
        };
        u.last_activity = Instant::now();
        guard.idle_gen = guard.idle_gen.wrapping_add(1);
        guard.idle_gen
    };
    schedule_idle_lock(&state, &app, next_gen);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_roundtrip_and_domain_matching() {
        let dir = std::env::temp_dir().join(format!("sitesangam_vault_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join(VAULT_FILE_NAME);

        let kdf = KdfParams {
            name: "scrypt".to_owned(),
            n: 1 << 14,
            r: 8,
            p: 1,
        };
        let mut salt = vec![0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let key = derive_key("SecretMaster9", &salt, &kdf).unwrap();

        let entry = VaultEntry {
            id: Uuid::new_v4().to_string(),
            title: "GitHub Work".to_owned(),
            username: "venkat@example.com".to_owned(),
            password: "p@ssword-123".to_owned(),
            domains: vec!["github.com".to_owned()],
            notes: "work account".to_owned(),
            created_ms: 1_700_000_000_000,
            updated_ms: 1_700_000_000_000,
        };
        let unlocked = UnlockedState {
            key,
            salt,
            kdf,
            entries: vec![entry.clone()],
            last_activity: Instant::now(),
        };
        persist_unlocked(&file_path, &unlocked).unwrap();

        let loaded = read_vault_file(&file_path).unwrap();
        let reopened = open_vault_file(&loaded, "SecretMaster9").unwrap();
        assert_eq!(reopened.entries.len(), 1);
        assert_eq!(reopened.entries[0].username, "venkat@example.com");
        assert!(open_vault_file(&loaded, "WrongPass").is_err());

        assert!(domain_matches_host("github.com", "github.com"));
        assert!(domain_matches_host("github.com", "gist.github.com"));
        assert!(!domain_matches_host("github.com", "mygithub.com"));

        let _ = fs::remove_dir_all(&dir);
    }
}
