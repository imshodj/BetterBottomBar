//! Programs on this computer that plugins may talk to. So far Discord, whose desktop app listens on a
//! local socket: each message is an opcode and a length, four bytes each, then JSON.

use serde_json::Value;
use std::io::{Read, Write};

const LARGEST: usize = 16 << 20;

pub struct Link {
    #[cfg(unix)]
    out: std::sync::Mutex<std::os::unix::net::UnixStream>,
}

pub fn frame(op: u32, v: &Value) -> Vec<u8> {
    let body = v.to_string().into_bytes();
    let mut b = Vec::with_capacity(body.len() + 8);
    b.extend(op.to_le_bytes());
    b.extend((body.len() as u32).to_le_bytes());
    b.extend(body);
    b
}

pub fn read_frame(r: &mut impl Read) -> Result<(u32, Value), String> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head).map_err(|e| e.to_string())?;
    let (op, n) = (u32::from_le_bytes(head[..4].try_into().unwrap()), u32::from_le_bytes(head[4..].try_into().unwrap()) as usize);
    if n > LARGEST {
        return Err("a message too large to read".into());
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok((op, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

#[cfg(unix)]
impl Link {
    pub fn open(name: &str, hello: &Value, on: impl Fn(Result<Value, String>) + Send + 'static) -> Result<Link, String> {
        use std::os::unix::net::UnixStream;
        if name != "discord" {
            return Err(format!("there is no channel {name:?}"));
        }
        let base = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().find_map(|k| std::env::var_os(k)).map(std::path::PathBuf::from).unwrap_or_else(|| "/tmp".into());
        // Flatpak and Snap keep it one folder further down.
        let found = ["", "app/com.discordapp.Discord", "snap.discord"]
            .iter()
            .flat_map(|d| (0..10).map(move |n| (d, n)))
            .find_map(|(d, n)| UnixStream::connect(base.join(d).join(format!("discord-ipc-{n}"))).ok());
        let s = found.ok_or("Discord is not running")?;
        let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(1)));
        let mut r = s.try_clone().map_err(|e| e.to_string())?;
        let mut answer = s.try_clone().map_err(|e| e.to_string())?;
        (&s).write_all(&frame(0, hello)).map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("plugin channel".into())
            .spawn(move || loop {
                match read_frame(&mut r) {
                    Ok((3, v)) => {
                        let _ = answer.write_all(&frame(4, &v));
                    }
                    Ok((2, v)) => return on(Err(v["message"].as_str().unwrap_or("Discord closed the connection").to_string())),
                    Ok((_, v)) => on(Ok(v)),
                    Err(e) => return on(Err(e)),
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Link { out: std::sync::Mutex::new(s) })
    }

    pub fn send(&self, v: &Value) -> Result<(), String> {
        self.out.lock().map_err(|_| "closed")?.write_all(&frame(1, v)).map_err(|e| e.to_string())
    }
}

#[cfg(unix)]
impl Drop for Link {
    fn drop(&mut self) {
        // The reader holds a copy; this ends both.
        if let Ok(s) = self.out.lock() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// On Windows Discord listens on a named pipe, which needs overlapped reads and writes: still to come.
#[cfg(not(unix))]
impl Link {
    pub fn open(name: &str, _: &Value, _: impl Fn(Result<Value, String>) + Send + 'static) -> Result<Link, String> {
        Err(format!("{name} cannot be reached on this system yet"))
    }
    pub fn send(&self, _: &Value) -> Result<(), String> {
        Err("closed".into())
    }
}
