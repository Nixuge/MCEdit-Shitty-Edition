use directories::ProjectDirs;
use mcedit_core::DimensionId;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

const MAX_EXTERNAL_REQUEST_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum ExternalOpenKind {
    OpenWorld {
        path: PathBuf,
    },
    CompareWorlds {
        world_a: PathBuf,
        world_b: PathBuf,
        offset: Option<[i32; 3]>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExternalOpenRequest {
    pub raw: String,
    pub kind: ExternalOpenKind,
    pub dimension: Option<DimensionId>,
    pub pos: Option<[f32; 3]>,
    pub yaw_deg: Option<f32>,
    pub pitch_deg: Option<f32>,
}

/// Returns true if `arg` looks like a URL scheme (e.g. `mcedit://...` or `file://...`).
pub fn is_url_like(arg: &str) -> bool {
    let trimmed = arg.trim();
    if let Some((scheme, _)) = trimmed.split_once("://") {
        !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    } else {
        false
    }
}

/// Parses and validates an external `mcedit://` URL, `file://` URL, or filesystem world path.
/// Enforces strict guardrails:
/// - rejects control chars, NUL bytes, oversized inputs, and unknown schemes/actions
/// - canonicalizes paths and requires every target to be a real Minecraft world (`level.dat`)
/// - validates all numeric parameters (`pos`, `yaw`, `pitch`, `offset`, `dim`)
pub fn parse_external_request(raw: &str) -> Result<ExternalOpenRequest, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty external open request".to_string());
    }
    if trimmed.len() > MAX_EXTERNAL_REQUEST_BYTES {
        return Err("external open request exceeds maximum allowed length".to_string());
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err("external open request contains invalid control characters".to_string());
    }

    if let Some(rest) = strip_prefix_ascii_ci(trimmed, "mcedit://") {
        return parse_mcedit_url(trimmed, rest);
    }

    if let Some(rest) = strip_prefix_ascii_ci(trimmed, "file://") {
        let decoded = parse_file_url_path(rest)?;
        let world_path = validate_world_path(&decoded)?;
        return Ok(ExternalOpenRequest {
            raw: trimmed.to_string(),
            kind: ExternalOpenKind::OpenWorld { path: world_path },
            dimension: None,
            pos: None,
            yaw_deg: None,
            pitch_deg: None,
        });
    }

    if is_url_like(trimmed) {
        return Err("unsupported URL scheme (expected mcedit://)".to_string());
    }

    let world_path = validate_world_path(Path::new(trimmed))?;
    Ok(ExternalOpenRequest {
        raw: trimmed.to_string(),
        kind: ExternalOpenKind::OpenWorld { path: world_path },
        dimension: None,
        pos: None,
        yaw_deg: None,
        pitch_deg: None,
    })
}

fn parse_mcedit_url(full: &str, rest: &str) -> Result<ExternalOpenRequest, String> {
    let (action_raw, query) = match rest.split_once('?') {
        Some((a, q)) => (a, q),
        None => (rest, ""),
    };
    let action = action_raw.trim_matches('/').to_ascii_lowercase();

    let mut path_param: Option<String> = None;
    let mut a_param: Option<String> = None;
    let mut b_param: Option<String> = None;
    let mut dim_param: Option<DimensionId> = None;
    let mut pos_param: Option<[f32; 3]> = None;
    let mut yaw_param: Option<f32> = None;
    let mut pitch_param: Option<f32> = None;
    let mut offset_param: Option<[i32; 3]> = None;

    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (k_raw, v_raw) = pair
            .split_once('=')
            .ok_or_else(|| format!("malformed query parameter '{pair}'"))?;
        let key = percent_decode(k_raw, true)?.to_ascii_lowercase();
        let val = percent_decode(v_raw, true)?;
        match key.as_str() {
            "path" | "world" => path_param = Some(val),
            "a" | "world_a" => a_param = Some(val),
            "b" | "world_b" => b_param = Some(val),
            "dim" | "dimension" => dim_param = Some(parse_dim(&val)?),
            "pos" => pos_param = Some(parse_pos3(&val)?),
            "yaw" => yaw_param = Some(parse_yaw(&val)?),
            "pitch" => pitch_param = Some(parse_pitch(&val)?),
            "offset" => offset_param = Some(parse_offset3(&val)?),
            other => return Err(format!("unknown URL parameter '{other}'")),
        }
    }

    let kind = match action.as_str() {
        "open" => {
            let p = path_param.ok_or("mcedit://open requires a 'path' parameter")?;
            let canonical = validate_world_path(Path::new(&p))?;
            ExternalOpenKind::OpenWorld { path: canonical }
        }
        "compare" => {
            let a = a_param.ok_or("mcedit://compare requires an 'a' world path parameter")?;
            let b = b_param.ok_or("mcedit://compare requires a 'b' world path parameter")?;
            let world_a = validate_world_path(Path::new(&a))?;
            let world_b = validate_world_path(Path::new(&b))?;
            ExternalOpenKind::CompareWorlds {
                world_a,
                world_b,
                offset: offset_param,
            }
        }
        "" => return Err("missing action in URL (use mcedit://open?path=... or mcedit://compare?a=...&b=...)".to_string()),
        other => return Err(format!("unsupported mcedit:// action '{other}' (expected 'open' or 'compare')")),
    };

    Ok(ExternalOpenRequest {
        raw: full.to_string(),
        kind,
        dimension: dim_param,
        pos: pos_param,
        yaw_deg: yaw_param,
        pitch_deg: pitch_param,
    })
}

fn validate_world_path(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        return Err(format!("path does not exist: {}", path.display()));
    }
    let canon = std::fs::canonicalize(path)
        .map_err(|e| format!("cannot resolve path '{}': {e}", path.display()))?;
    if canon.is_dir() {
        if !canon.join("level.dat").is_file() {
            return Err(format!(
                "folder is not a Minecraft world (missing level.dat): {}",
                canon.display()
            ));
        }
        Ok(canon)
    } else if canon.is_file() {
        let fname = canon
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !fname.eq_ignore_ascii_case("level.dat") {
            return Err(format!(
                "file is not a Minecraft level.dat world file: {}",
                canon.display()
            ));
        }
        // Normalize to parent world directory so display & compare stay consistent
        Ok(canon.parent().map(Path::to_path_buf).unwrap_or(canon))
    } else {
        Err(format!("unsupported path type: {}", canon.display()))
    }
}

fn parse_file_url_path(rest: &str) -> Result<PathBuf, String> {
    let stripped = rest
        .strip_prefix("localhost/")
        .map(|s| format!("/{s}"))
        .unwrap_or_else(|| rest.to_string());
    let decoded = percent_decode(&stripped, false)?;
    #[cfg(target_os = "windows")]
    let decoded = {
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
            decoded[1..].to_string()
        } else {
            decoded
        }
    };
    Ok(PathBuf::from(decoded))
}

fn parse_dim(s: &str) -> Result<DimensionId, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "overworld" | "minecraft:overworld" | "0" => Ok(DimensionId::Overworld),
        "nether" | "the_nether" | "minecraft:the_nether" | "-1" => Ok(DimensionId::Nether),
        "end" | "the_end" | "minecraft:the_end" | "1" => Ok(DimensionId::End),
        other => other
            .parse::<i32>()
            .map(DimensionId::from_id)
            .map_err(|_| format!("invalid dimension '{s}'")),
    }
}

fn parse_pos3(s: &str) -> Result<[f32; 3], String> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("pos must be 'x,y,z' (got '{s}')"));
    }
    let x: f32 = parts[0]
        .trim()
        .parse()
        .map_err(|_| format!("invalid pos X '{}'", parts[0]))?;
    let y: f32 = parts[1]
        .trim()
        .parse()
        .map_err(|_| format!("invalid pos Y '{}'", parts[1]))?;
    let z: f32 = parts[2]
        .trim()
        .parse()
        .map_err(|_| format!("invalid pos Z '{}'", parts[2]))?;
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return Err("pos coordinates must be finite numbers".to_string());
    }
    if x.abs() > 30_000_000.0 || z.abs() > 30_000_000.0 || !(-2048.0..=4096.0).contains(&y) {
        return Err("pos coordinates out of safe Minecraft world bounds".to_string());
    }
    Ok([x, y, z])
}

fn parse_offset3(s: &str) -> Result<[i32; 3], String> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("offset must be 'x,y,z' (got '{s}')"));
    }
    let parse_i = |v: &str| -> Result<i32, String> {
        let n: i32 = v
            .trim()
            .parse()
            .map_err(|_| format!("invalid offset integer '{v}'"))?;
        if n.abs() > 30_000_000 {
            return Err(format!("offset value {n} out of bounds"));
        }
        Ok(n)
    };
    Ok([parse_i(parts[0])?, parse_i(parts[1])?, parse_i(parts[2])?])
}

fn parse_yaw(s: &str) -> Result<f32, String> {
    let v: f32 = s
        .trim()
        .parse()
        .map_err(|_| format!("invalid yaw '{s}'"))?;
    if !v.is_finite() {
        return Err("yaw must be finite".to_string());
    }
    Ok(v.rem_euclid(360.0))
}

fn parse_pitch(s: &str) -> Result<f32, String> {
    let v: f32 = s
        .trim()
        .parse()
        .map_err(|_| format!("invalid pitch '{s}'"))?;
    if !v.is_finite() {
        return Err("pitch must be finite".to_string());
    }
    Ok(v.clamp(-89.9, 89.9))
}

fn strip_prefix_ascii_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn percent_decode(input: &str, plus_as_space: bool) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err("truncated percent-encoding in URL".to_string());
                }
                let hi = hex_nibble(bytes[i + 1])?;
                let lo = hex_nibble(bytes[i + 2])?;
                let byte = (hi << 4) | lo;
                if byte == 0 {
                    return Err("URL contains forbidden NUL byte".to_string());
                }
                out.push(byte);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "URL contains invalid UTF-8".to_string())
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("invalid hex digit in percent-encoding".to_string()),
    }
}

// ---------------------------------------------------------------------------
// Single-instance local IPC (same-user only; active ONLY when enabled!)
// ---------------------------------------------------------------------------

fn ipc_base_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("net", "mcedit-unified", "mcedit-rs") {
        proj.runtime_dir()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| proj.cache_dir().to_path_buf())
    } else {
        std::env::temp_dir().join("mcedit-rs")
    }
}

#[cfg(unix)]
fn ipc_socket_path() -> PathBuf {
    ipc_base_dir().join("external-api.sock")
}

#[cfg(windows)]
fn ipc_lock_path() -> PathBuf {
    ipc_base_dir().join("external-api.ipc")
}

/// Attempts to forward an external open argument/URL to an already-running MCEdit instance
/// whose External API is enabled. Returns `true` if delivered successfully.
pub fn try_forward_to_running_instance(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > MAX_EXTERNAL_REQUEST_BYTES || raw.contains(['\n', '\r', '\0']) {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let sock = ipc_socket_path();
        if !sock.exists() {
            return false;
        }
        let Ok(mut stream) = UnixStream::connect(&sock) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        if writeln!(stream, "{raw}").is_err() || stream.flush().is_err() {
            return false;
        }
        let mut resp = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut resp).is_ok() && resp.trim() == "OK"
    }

    #[cfg(windows)]
    {
        use std::net::TcpStream;
        let lock = ipc_lock_path();
        let Ok(text) = std::fs::read_to_string(&lock) else {
            return false;
        };
        let mut lines = text.lines();
        let Some(port) = lines.next().and_then(|s| s.parse::<u16>().ok()) else {
            return false;
        };
        let Some(token) = lines.next() else {
            return false;
        };
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        if writeln!(stream, "{token}\t{raw}").is_err() || stream.flush().is_err() {
            return false;
        }
        let mut resp = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut resp).is_ok() && resp.trim() == "OK"
    }
}

/// Live local IPC listener; exists ONLY while `config.external_open_enabled == true`.
pub struct ExternalIpcServer {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    #[cfg(unix)]
    socket_path: PathBuf,
    #[cfg(windows)]
    lock_path: PathBuf,
}

impl ExternalIpcServer {
    pub fn start(on_request: impl Fn(String) + Send + 'static) -> Result<Self, String> {
        let dir = ipc_base_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create IPC dir {}: {e}", dir.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            use std::os::unix::net::UnixListener;

            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            let sock = ipc_socket_path();
            if sock.exists() {
                let _ = std::fs::remove_file(&sock);
            }
            let listener = UnixListener::bind(&sock)
                .map_err(|e| format!("failed to bind IPC socket {}: {e}", sock.display()))?;
            let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600));
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("failed to configure IPC socket: {e}"))?;

            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = stop.clone();
            let join = std::thread::Builder::new()
                .name("mcedit-external-ipc".into())
                .spawn(move || {
                    while !stop_bg.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
                                let mut line = String::new();
                                let mut reader = BufReader::new(&stream);
                                if reader.read_line(&mut line).is_ok() {
                                    let trimmed = line.trim().to_string();
                                    if !trimmed.is_empty()
                                        && trimmed.len() <= MAX_EXTERNAL_REQUEST_BYTES
                                    {
                                        on_request(trimmed);
                                        let _ = writeln!(stream, "OK");
                                        let _ = stream.flush();
                                    }
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(60));
                            }
                            Err(_) => {
                                std::thread::sleep(Duration::from_millis(120));
                            }
                        }
                    }
                })
                .map_err(|e| format!("failed to spawn IPC thread: {e}"))?;

            Ok(Self {
                stop,
                join: Some(join),
                socket_path: sock,
            })
        }

        #[cfg(windows)]
        {
            use std::net::TcpListener;
            let listener = TcpListener::bind(("127.0.0.1", 0))
                .map_err(|e| format!("failed to bind loopback IPC: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("failed to read IPC port: {e}"))?
                .port();
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("failed to configure IPC listener: {e}"))?;

            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let token = format!("{:032x}{:08x}", nanos ^ 0xA5A5_5A5A_1234_5678, std::process::id());
            let lock_path = ipc_lock_path();
            std::fs::write(&lock_path, format!("{port}\n{token}\n"))
                .map_err(|e| format!("failed to write IPC lockfile: {e}"))?;

            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = stop.clone();
            let join = std::thread::Builder::new()
                .name("mcedit-external-ipc".into())
                .spawn(move || {
                    while !stop_bg.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
                                let mut line = String::new();
                                let mut reader = BufReader::new(&stream);
                                if reader.read_line(&mut line).is_ok()
                                    && let Some((tok, payload)) = line.trim_end_matches(['\r', '\n']).split_once('\t')
                                    && tok == token
                                    && !payload.is_empty()
                                    && payload.len() <= MAX_EXTERNAL_REQUEST_BYTES
                                {
                                    on_request(payload.to_string());
                                    let _ = writeln!(stream, "OK");
                                    let _ = stream.flush();
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(60));
                            }
                            Err(_) => {
                                std::thread::sleep(Duration::from_millis(120));
                            }
                        }
                    }
                })
                .map_err(|e| format!("failed to spawn IPC thread: {e}"))?;

            Ok(Self {
                stop,
                join: Some(join),
                lock_path,
            })
        }
    }
}

impl Drop for ExternalIpcServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.socket_path);
        #[cfg(windows)]
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

// ---------------------------------------------------------------------------
// OS URL Scheme Registration (`mcedit://`)
// ---------------------------------------------------------------------------

pub fn register_os_url_handler() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        // Walk up to find enclosing `.app` bundle (e.g. `MCEdit-Unified.app/Contents/MacOS/mcedit-rs`)
        let app_bundle = exe
            .ancestors()
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                "Run MCEdit from MCEdit-Unified.app to register the macOS mcedit:// URL handler."
                    .to_string()
            })?;
        let lsregister = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
        let status = std::process::Command::new(lsregister)
            .args(["-f"])
            .arg(&app_bundle)
            .status()
            .map_err(|e| format!("failed to invoke lsregister: {e}"))?;
        if !status.success() {
            return Err(format!("lsregister exited with {status}"));
        }
        Ok(format!(
            "Registered mcedit:// with macOS Launch Services ({})",
            app_bundle.display()
        ))
    }

    #[cfg(target_os = "linux")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let base = directories::BaseDirs::new()
            .ok_or_else(|| "cannot determine user data directory".to_string())?;
        let apps_dir = base.data_dir().join("applications");
        std::fs::create_dir_all(&apps_dir)
            .map_err(|e| format!("failed to create {}: {e}", apps_dir.display()))?;
        let desktop_path = apps_dir.join("mcedit-rs.desktop");
        let desktop_content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=MCEdit Unified\n\
             Exec=\"{}\" %u\n\
             Terminal=false\n\
             Categories=Game;Utility;\n\
             MimeType=x-scheme-handler/mcedit;\n",
            exe.display()
        );
        std::fs::write(&desktop_path, desktop_content)
            .map_err(|e| format!("failed to write {}: {e}", desktop_path.display()))?;
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", "mcedit-rs.desktop", "x-scheme-handler/mcedit"])
            .status();
        Ok(format!("Registered mcedit:// handler at {}", desktop_path.display()))
    }

    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let cmd_val = format!("\"{}\" \"%1\"", exe.display());
        let run_reg = |args: &[&str]| -> Result<(), String> {
            let st = std::process::Command::new("reg.exe")
                .args(args)
                .status()
                .map_err(|e| format!("failed to run reg.exe: {e}"))?;
            if !st.success() {
                return Err(format!("reg.exe failed with {st}"));
            }
            Ok(())
        };
        run_reg(&["add", r"HKCU\Software\Classes\mcedit", "/ve", "/d", "URL:MCEdit World Protocol", "/f"])?;
        run_reg(&["add", r"HKCU\Software\Classes\mcedit", "/v", "URL Protocol", "/d", "", "/f"])?;
        run_reg(&["add", r"HKCU\Software\Classes\mcedit\shell\open\command", "/ve", "/d", &cmd_val, "/f"])?;
        Ok("Registered mcedit:// URL handler in HKCU\\Software\\Classes\\mcedit".to_string())
    }
}

pub fn unregister_os_url_handler() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let app_bundle = exe
            .ancestors()
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
            .map(Path::to_path_buf)
            .ok_or_else(|| "Not running inside MCEdit-Unified.app".to_string())?;
        let lsregister = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
        let _ = std::process::Command::new(lsregister)
            .args(["-u"])
            .arg(&app_bundle)
            .status();
        Ok("Unregistered MCEdit-Unified.app from macOS Launch Services".to_string())
    }

    #[cfg(target_os = "linux")]
    {
        let base = directories::BaseDirs::new()
            .ok_or_else(|| "cannot determine user data directory".to_string())?;
        let desktop_path = base.data_dir().join("applications").join("mcedit-rs.desktop");
        if desktop_path.exists() {
            std::fs::remove_file(&desktop_path)
                .map_err(|e| format!("failed to remove {}: {e}", desktop_path.display()))?;
        }
        Ok("Removed ~/.local/share/applications/mcedit-rs.desktop".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("reg.exe")
            .args(["delete", r"HKCU\Software\Classes\mcedit", "/f"])
            .status();
        Ok("Removed mcedit:// handler from Windows Registry".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_dummy_world(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("level.dat"), b"dummy").unwrap();
    }

    #[test]
    fn parses_open_compare_and_enforces_guardrails() {
        let base = std::env::temp_dir().join(format!("mcedit_ext_api_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let world_a = base.join("My World A");
        let world_b = base.join("World_B");
        let not_a_world = base.join("random_dir");
        make_dummy_world(&world_a);
        make_dummy_world(&world_b);
        std::fs::create_dir_all(&not_a_world).unwrap();

        let enc_a = world_a.display().to_string().replace(' ', "%20");
        let enc_b = world_b.display().to_string();

        // 1. Valid mcedit://open with dim, pos, yaw, pitch
        let url = format!("mcedit://open?path={enc_a}&dim=nether&pos=12.5,70,-45.25&yaw=90&pitch=-15");
        let req = parse_external_request(&url).expect("valid open url must parse");
        assert_eq!(
            req.kind,
            ExternalOpenKind::OpenWorld {
                path: std::fs::canonicalize(&world_a).unwrap()
            }
        );
        assert_eq!(req.dimension, Some(DimensionId::Nether));
        assert_eq!(req.pos, Some([12.5, 70.0, -45.25]));
        assert_eq!(req.yaw_deg, Some(90.0));
        assert_eq!(req.pitch_deg, Some(-15.0));

        // 2. Valid mcedit://compare with sub-chunk offset
        let cmp_url = format!("mcedit://compare?a={enc_a}&b={enc_b}&offset=2,-1,3");
        let cmp = parse_external_request(&cmp_url).expect("valid compare url must parse");
        assert_eq!(
            cmp.kind,
            ExternalOpenKind::CompareWorlds {
                world_a: std::fs::canonicalize(&world_a).unwrap(),
                world_b: std::fs::canonicalize(&world_b).unwrap(),
                offset: Some([2, -1, 3]),
            }
        );

        // 3. Guardrail rejections: non-world dir, unknown scheme, NUL byte, unknown action, bad pos
        assert!(parse_external_request(&format!("mcedit://open?path={}", not_a_world.display())).is_err());
        assert!(parse_external_request("https://example.com/evil").is_err());
        assert!(parse_external_request(&format!("mcedit://open?path={enc_a}%00evil")).is_err());
        assert!(parse_external_request(&format!("mcedit://exec?path={enc_a}")).is_err());
        assert!(parse_external_request(&format!("mcedit://open?path={enc_a}&pos=1e9,70,0")).is_err());
        assert!(parse_external_request(&format!("mcedit://open?path={enc_a}&bogus=1")).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
