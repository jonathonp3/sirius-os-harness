//! Temporary per-chat long-context memory profiles.
//!
//! Vega implements this in its GTK shell. Lyra is a browser client of the
//! server, so the server owns the same contract for it: write the profile
//! overlay read by `sirius-harness-llama-start`, restart llama-server, and
//! remove the overlay when the chat, model, or app changes.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub const LONG_CONTEXT_TOKENS: usize = 49_152;

#[derive(Debug, Serialize, Deserialize)]
struct SessionProfile {
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    session: String,
    #[serde(default)]
    ctx_size: usize,
    #[serde(default)]
    kv_offload: bool,
    #[serde(default)]
    mmproj_offload: bool,
}

/// Serialises profile switches and owns the temporary session-profile file.
pub struct MemoryProfileManager {
    lock: Mutex<()>,
    profile_path: PathBuf,
    helper_path: PathBuf,
}

impl Default for MemoryProfileManager {
    fn default() -> Self {
        let profile_path =
            harness_engine::config_home().join("sirius-harness/session-profile.json");
        let helper_path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(".local/bin/sirius-harness-modelctl");
        Self {
            lock: Mutex::new(()),
            profile_path,
            helper_path,
        }
    }
}

impl MemoryProfileManager {
    fn read_profile(&self) -> Option<SessionProfile> {
        let text = std::fs::read_to_string(&self.profile_path).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn remove_profile(&self) -> Result<bool, String> {
        match std::fs::remove_file(&self.profile_path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(format!("removing {}: {error}", self.profile_path.display())),
        }
    }

    fn write_profile(&self, session: &str) -> Result<(), String> {
        if let Some(parent) = self.profile_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("creating {}: {error}", parent.display()))?;
        }
        let temp = self.profile_path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(&serde_json::json!({
            "pid": std::process::id(),
            "session": session,
            "ctx_size": LONG_CONTEXT_TOKENS,
            "kv_offload": false,
            "mmproj_offload": false,
        }))
        .map_err(|error| error.to_string())?;
        std::fs::write(&temp, body)
            .map_err(|error| format!("writing {}: {error}", temp.display()))?;
        std::fs::rename(&temp, &self.profile_path)
            .map_err(|error| format!("installing {}: {error}", self.profile_path.display()))
    }

    fn modelctl(&self, args: &[&str]) -> Result<String, String> {
        let output = Command::new(&self.helper_path)
            .args(args)
            .output()
            .map_err(|error| format!("running {}: {error}", self.helper_path.display()))?;
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() { stdout } else { stderr });
        }
        Ok(stdout)
    }

    fn context_cap_allows_long() -> bool {
        match std::env::var("HARNESS_CONTEXT_LIMIT") {
            Ok(raw) => raw
                .parse::<usize>()
                .map_or(true, |cap| cap >= LONG_CONTEXT_TOKENS),
            Err(_) => true,
        }
    }

    fn pid_alive(pid: u32) -> bool {
        pid > 0 && Path::new("/proc").join(pid.to_string()).exists()
    }

    /// Expanding a nearby local run to 49,152 tokens with KV on CPU.
    ///
    /// Returns the new limit only after the restarted model server is healthy.
    /// On failure the overlay is removed and the previous profile is restored.
    pub fn promote(&self, session: &str, _required: usize, current_limit: usize) -> Option<usize> {
        if current_limit >= LONG_CONTEXT_TOKENS || !Self::context_cap_allows_long() {
            return None;
        }
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let self_pid = std::process::id();

        if let Some(profile) = self.read_profile() {
            if profile.pid != self_pid {
                if Self::pid_alive(profile.pid) {
                    return None;
                }
                let _ = self.remove_profile();
            } else if profile.session == session && profile.ctx_size >= LONG_CONTEXT_TOKENS {
                return Some(LONG_CONTEXT_TOKENS);
            }
        }

        if let Err(error) = self.write_profile(session) {
            eprintln!("[memory-profile] could not write long profile: {error}");
            return None;
        }
        if let Err(error) = self.modelctl(&["restart"]) {
            eprintln!("[memory-profile] long profile restart failed: {error}");
            let _ = self.remove_profile();
            let _ = self.modelctl(&["restart"]);
            return None;
        }
        Some(LONG_CONTEXT_TOKENS)
    }

    /// Reset the long profile when the active chat differs from its owner.
    ///
    /// `session = None` means no chat is selected (for example a brand-new
    /// chat or app shutdown) and always resets an owned long profile.
    pub fn sync_session(&self, session: Option<&str>) -> Result<bool, String> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let Some(profile) = self.read_profile() else {
            return Ok(false);
        };
        if profile.pid != std::process::id() {
            return Ok(false);
        }
        if session.map_or(false, |session| session == profile.session) {
            return Ok(false);
        }
        self.remove_profile()?;
        self.modelctl(&["restart"])?;
        Ok(true)
    }

    /// Reset and reload the model server with the default profile.
    pub fn reset(&self) -> Result<bool, String> {
        self.sync_session(None)
    }

    /// Remove an owned overlay without restarting the model server.
    ///
    /// Used by endpoints that will restart or reload the backend themselves.
    pub fn clear_owned(&self) -> Result<bool, String> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let Some(profile) = self.read_profile() else {
            return Ok(false);
        };
        if profile.pid != std::process::id() {
            return Ok(false);
        }
        self.remove_profile()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn manager_with_helper(tag: &str, exit_code: u8) -> (MemoryProfileManager, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "harness-memory-profile-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        let helper = root.join("bin/sirius-harness-modelctl");
        fs::write(
            &helper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}/modelctl.log\"\nexit {}\n",
                root.display(),
                exit_code
            ),
        )
        .unwrap();
        let mut permissions = fs::metadata(&helper).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&helper, permissions).unwrap();
        let manager = MemoryProfileManager {
            lock: Mutex::new(()),
            profile_path: root.join("session-profile.json"),
            helper_path: helper,
        };
        (manager, root)
    }

    #[test]
    fn promote_writes_profile_and_resets_on_chat_change() {
        let (manager, root) = manager_with_helper("promote", 0);
        assert_eq!(
            manager.promote("chat-a", 30_000, 32_768),
            Some(LONG_CONTEXT_TOKENS)
        );
        let profile: SessionProfile =
            serde_json::from_str(&fs::read_to_string(&manager.profile_path).unwrap()).unwrap();
        assert_eq!(profile.pid, std::process::id());
        assert_eq!(profile.session, "chat-a");
        assert_eq!(profile.ctx_size, LONG_CONTEXT_TOKENS);
        assert!(!profile.kv_offload);
        assert!(!profile.mmproj_offload);

        // Same chat keeps the profile and does not restart the server.
        assert!(!manager.sync_session(Some("chat-a")).unwrap());
        // A different chat clears it and reloads the default profile.
        assert!(manager.sync_session(Some("chat-b")).unwrap());
        assert!(!manager.profile_path.exists());
        let calls = fs::read_to_string(root.join("modelctl.log")).unwrap();
        assert_eq!(calls.lines().count(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_promotion_removes_the_overlay() {
        let (manager, root) = manager_with_helper("failed", 1);
        assert_eq!(manager.promote("chat-a", 30_000, 32_768), None);
        assert!(!manager.profile_path.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn clear_owned_removes_only_this_process_profile() {
        let (manager, root) = manager_with_helper("clear", 0);
        manager.write_profile("chat-a").unwrap();
        assert!(manager.clear_owned().unwrap());
        assert!(!manager.profile_path.exists());

        manager.write_profile("chat-a").unwrap();
        let mut foreign: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&manager.profile_path).unwrap()).unwrap();
        foreign["pid"] = serde_json::json!(0);
        fs::write(&manager.profile_path, foreign.to_string()).unwrap();
        assert!(!manager.clear_owned().unwrap());
        assert!(manager.profile_path.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
