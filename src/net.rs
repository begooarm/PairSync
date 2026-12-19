use crate::files::*;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 45873;
const CHUNK: usize = 60 * 1024;
const MAX_MESSAGE: usize = 16 * 1024 * 1024;
pub fn name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows".into())
}
pub enum Lan {
    Found(SocketAddr, String),
    Incoming(TcpStream),
    Error(String),
}
pub fn discover(tx: Sender<Lan>) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let port = listener.local_addr()?.port();
    let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT))
        .context("Поиск недоступен. Возможно, PairSync уже открыт.")?;
    udp.set_broadcast(true)?;
    udp.set_read_timeout(Some(Duration::from_millis(300)))?;
    let incoming = tx.clone();
    thread::spawn(move || {
        for conn in listener.incoming() {
            match conn {
                Ok(s) => {
                    if incoming.send(Lan::Incoming(s)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = incoming.send(Lan::Error(e.to_string()));
                    break;
                }
            }
        }
    });
    let token = format!("{}-{port}", std::process::id());
    let beacon = format!("PairSync1 {token} {port} {}", name());
    let mut last = None;
    let mut buf = [0; 512];
    loop {
        if last.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(2)) {
            last = Some(Instant::now());
            let mut sent = false;
            for i in if_addrs::get_if_addrs()? {
                if let if_addrs::IfAddr::V4(a) = i.addr
                    && !a.ip.is_loopback()
                    && let Some(ip) = a.broadcast
                {
                    sent |= udp.send_to(beacon.as_bytes(), (ip, PORT)).is_ok();
                }
            }
            if !sent {
                let _ = udp.send_to(beacon.as_bytes(), (Ipv4Addr::BROADCAST, PORT));
            }
        }
        match udp.recv_from(&mut buf) {
            Ok((n, mut addr)) => {
                if let Ok(msg) = std::str::from_utf8(&buf[..n]) {
                    let v: Vec<_> = msg.splitn(4, ' ').collect();
                    if let ["PairSync1", id, port, label] = v.as_slice()
                        && *id != token
                        && valid_name(label)
                        && let Ok(p) = port.parse::<u16>()
                        && p > 1024
                    {
                        addr.set_port(p);
                        tx.send(Lan::Found(addr, label.to_string()))?;
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                ) => {}
            Err(e) => return Err(e.into()),
        }
    }
}
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

struct Wire {
    tcp: TcpStream,
    noise: snow::TransportState,
}
impl Wire {
    fn open(mut tcp: TcpStream, host: bool) -> Result<(Self, String)> {
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(Duration::from_secs(8)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(60)))?;
        let builder =
            snow::Builder::new("Noise_NN_25519_ChaChaPoly_BLAKE2s".parse()?).prologue(b"PairSync1");
        let mut hs = if host {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        let mut buf = [0; 256];
        for send in [host, !host] {
            if send {
                let n = hs.write_message(&[], &mut buf)?;
                tcp.write_all(&buf[..n])?
            } else {
                let n = if host { 48 } else { 32 };
                tcp.read_exact(&mut buf[..n])?;
                hs.read_message(&buf[..n], &mut [])?;
            }
        }
        let h = hs.get_handshake_hash();
        let code = format!("{:02X}{:02X} {:02X}{:02X}", h[0], h[1], h[2], h[3]);
        let noise = hs.into_transport_mode()?;
        Ok((Self { tcp, noise }, code))
    }
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        ensure!(bytes.len() <= MAX_MESSAGE, "Слишком большой список файлов");
        self.tcp.write_all(&(bytes.len() as u32).to_be_bytes())?;
        let mut buf = [0; CHUNK + 16];
        for block in bytes.chunks(CHUNK) {
            let n = self.noise.write_message(block, &mut buf)?;
            self.tcp.write_all(&buf[..n])?;
        }
        Ok(())
    }
    fn recv(&mut self, max: usize) -> Result<Vec<u8>> {
        let mut len = [0; 4];
        self.tcp.read_exact(&mut len)?;
        let n = u32::from_be_bytes(len) as usize;
        ensure!(n > 0 && n <= max, "Неверный размер сообщения");
        let mut out = vec![0; n];
        let mut buf = [0; CHUNK + 16];
        for chunk in out.chunks_mut(CHUNK) {
            let len = chunk.len() + 16;
            self.tcp.read_exact(&mut buf[..len])?;
            self.noise.read_message(&buf[..len], chunk)?;
        }
        Ok(out)
    }
    fn put(&mut self, data: &impl Serialize) -> Result<()> {
        self.send(&serde_json::to_vec(data)?)
    }
    fn get<T: DeserializeOwned>(&mut self) -> Result<T> {
        Ok(serde_json::from_slice(&self.recv(MAX_MESSAGE)?)?)
    }
    fn exchange<T: Serialize + DeserializeOwned>(&mut self, host: bool, data: &T) -> Result<T> {
        if host {
            self.put(data)?;
            self.get()
        } else {
            let v = self.get()?;
            self.put(data)?;
            Ok(v)
        }
    }
    fn sync(&mut self, host: bool, phase: &str) -> Result<()> {
        ensure!(
            self.exchange(host, &phase.to_owned())? == phase,
            "Рассинхронизация соединения"
        );
        Ok(())
    }
}
pub enum Command {
    Accept,
    Folder(PathBuf, bool, Option<bool>),
    Apply(Choice),
}
pub enum Event {
    Socket(TcpStream),
    Verify(String, String),
    Connected,
    Scanning,
    MirrorRequest(String, bool),
    MirrorPreview(std::sync::Arc<Mirror>),
    Compared(String, Plan),
    Waiting(String),
    Progress(String, u64, u64),
    Sending(bool),
    Done,
    Failed(String),
}
#[derive(Serialize, Deserialize)]
struct Folder {
    #[serde(default)]
    filtered_mirror: bool,
    #[serde(default)]
    mirror_from_host: Option<bool>,
    label: String,
    git: bool,
}
pub enum Peer {
    Dial(SocketAddr),
    Listen(TcpStream),
}
pub fn session(peer: Peer, tx: &Sender<Event>, rx: Receiver<Command>) -> Result<()> {
    let host = matches!(peer, Peer::Dial(_));
    let stream = match peer {
        Peer::Dial(addr) => TcpStream::connect_timeout(&addr, Duration::from_secs(6))
            .context("Не удалось подключиться. Проверь локальную сеть и брандмауэр.")?,
        Peer::Listen(s) => s,
    };
    tx.send(Event::Socket(stream.try_clone()?))?;
    let (mut wire, code) = Wire::open(stream, host)?;
    let other = wire.exchange(host, &name())?;
    ensure!(valid_name(&other), "Некорректное имя устройства");
    tx.send(Event::Verify(other, code))?;
    wire.tcp.set_read_timeout(Some(Duration::from_secs(900)))?;
    if !host {
        ensure!(matches!(rx.recv()?, Command::Accept), "Запрос отклонён");
        wire.put(&true)?;
    } else {
        ensure!(wire.get::<bool>()?, "Запрос отклонён")
    }
    tx.send(Event::Connected)?;
    let Command::Folder(root, opt, source) = rx.recv()? else {
        bail!("Папка не выбрана")
    };
    let remote = wire.exchange(
        host,
        &Folder {
            filtered_mirror: true,
            mirror_from_host: source,
            label: root.display().to_string(),
            git: opt,
        },
    )?;
    if let Some(from_host) = if host {
        source
    } else {
        remote.mirror_from_host
    } {
        ensure!(
            remote.filtered_mirror,
            "Обнови PairSync на втором устройстве для полной замены"
        );
        if !host {
            tx.send(Event::MirrorRequest(remote.label.clone(), from_host))?;
            ensure!(matches!(rx.recv()?, Command::Accept), "Замена отменена");
        } else {
            tx.send(Event::Waiting(remote.label.clone()))?;
        }
        wire.sync(host, "mirror")?;
        tx.send(Event::Scanning)?;
        let own = scan_full(&root)?;
        let other = wire.exchange(host, &own)?;
        let sending = host == from_host;
        let (src, dst) = if sending {
            (&own, &other)
        } else {
            (&other, &own)
        };
        let plan = std::sync::Arc::new(mirror(src, dst, from_host)?);
        if host {
            tx.send(Event::MirrorPreview(plan.clone()))?;
            ensure!(matches!(rx.recv()?, Command::Accept), "Замена отменена");
        } else {
            tx.send(Event::Waiting(remote.label))?;
        }
        wire.sync(host, "confirmed")?;
        ensure!(scan_full(&root)? == own, "После сравнения папка изменилась");
        let stage = if sending {
            None
        } else {
            Some(Stage::full(&root, src)?)
        };
        wire.sync(host, "ready")?;
        let mut done = 0;
        tx.send(Event::Sending(sending))?;
        for x in &plan.changes {
            transfer(
                &mut wire,
                &root,
                stage.as_ref(),
                x,
                &src.files[&x.path],
                host,
                |n| {
                    done += n;
                    let _ = tx.send(Event::Progress(x.path.clone(), done, plan.bytes));
                },
            )?;
        }
        tx.send(Event::Progress(
            "Проверка файлов…".into(),
            plan.bytes,
            plan.bytes,
        ))?;
        let (current, excluded) = scan_mirror(&root)?;
        ensure!(current == own, "Во время передачи папка изменилась");
        wire.sync(host, "verified")?;
        if let Some(stage) = stage {
            stage.replace(&root, &excluded)?;
        }
        wire.sync(host, "done")?;
        tx.send(Event::Done)?;
        return Ok(());
    }
    let git = opt && remote.git;
    tx.send(Event::Scanning)?;
    let own = scan(&root, git)?;
    let other = wire.exchange(host, &own)?;
    ensure!(git || !other.git, "Перенос .git отключён");
    let (a, b) = if host { (&own, &other) } else { (&other, &own) };
    let plan = compare(a, b)?;
    let c = if host {
        tx.send(Event::Compared(remote.label, plan.clone()))?;
        let Command::Apply(choice) = rx.recv()? else {
            bail!("Отмена")
        };
        wire.put(&choice)?;
        choice
    } else {
        tx.send(Event::Waiting(remote.label))?;
        wire.get::<Choice>()?
    };
    let list = actions(&plan, &c, a, b)?;
    let (_, total) = plan.summary(&c);
    wire.tcp.set_read_timeout(Some(Duration::from_secs(120)))?;
    check_unchanged(&root, &own, git)?;
    let stage = Stage::new(&root)?;
    if c.git_from_host == Some(!host) {
        stage.git_dirs(&other)?;
    }
    wire.sync(host, "ready")?;
    let mut done = 0;
    for x in &list {
        if c.discard.contains(&x.path) {
            continue;
        }
        let info = &if x.from_host { a } else { b }.files[&x.path];
        tx.send(Event::Sending(x.from_host == host))?;
        transfer(&mut wire, &root, Some(&stage), x, info, host, |n| {
            done += n;
            let _ = tx.send(Event::Progress(x.path.clone(), done, total));
        })?;
    }
    tx.send(Event::Progress("Проверка файлов…".into(), total, total))?;
    check_unchanged(&root, &own, git)?;
    wire.sync(host, "verified")?;
    tx.send(Event::Progress(
        "Применение изменений…".into(),
        total,
        total,
    ))?;
    stage.commit(&root, &own, &list, &c, host)?;
    wire.sync(host, "done")?;
    tx.send(Event::Done)?;
    Ok(())
}
fn transfer(
    w: &mut Wire,
    root: &Path,
    stage: Option<&Stage>,
    x: &Change,
    info: &Stamp,
    host: bool,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let sending = x.from_host == host;
    let mut f = if sending {
        File::open(root.join(&x.path))?
    } else {
        stage.context("Нет временной папки")?.create(&x.path)?
    };
    let mut hash = blake3::Hasher::new();
    let mut remain = x.size;
    let mut buf = [0; CHUNK];
    while remain > 0 {
        let n = remain.min(CHUNK as u64) as usize;
        if sending {
            f.read_exact(&mut buf[..n])?;
            w.send(&buf[..n])?;
            hash.update(&buf[..n]);
        } else {
            let bytes = w.recv(n)?;
            ensure!(bytes.len() == n, "Неполный блок данных");
            hash.update(&bytes);
            f.write_all(&bytes)?;
        }
        remain -= n as u64;
        progress(n as u64);
    }
    ensure!(
        hash.finalize().to_string() == info.hash,
        "Изменилось содержимое: {}",
        x.path
    );
    if !sending {
        f.sync_all()?;
        set_time(&f, info.ticks)?
    }
    Ok(())
}
