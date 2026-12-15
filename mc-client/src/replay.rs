//! Gravação MCPR de protocolo 47. Compressão e disco ficam fora da thread de rede.
use mc_net::Packet;
use mc_protocol::{Reader, WriteExt, PROTOCOL_VERSION};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};
use crate::net::BoxErr;

const PACKETS: usize = 128;

enum Sample {
    Login(Packet),
    Server(Packet),
    Client(Vec<u8>),
}

#[derive(Clone)]
pub struct Sink {
    tx: SyncSender<(i32, Sample)>,
    start: Instant,
    truncated: Arc<AtomicBool>,
}

impl Sink {
    fn capture(&self, sample: Sample) {
        if self.truncated.load(Ordering::Relaxed) {
            return;
        }
        let time = self.start.elapsed().as_millis().min(i32::MAX as u128) as i32;
        if self.tx.try_send((time, sample)).is_err() {
            self.truncated.store(true, Ordering::Relaxed);
        }
    }

    pub fn login(&self, packet: Packet) {
        self.capture(Sample::Login(packet));
    }

    pub fn server(&self, packet: &Packet) {
        // Keep-alive, chat, desconexão, mensagens de plugin e URL de pacote ficam fora da gravação.
        if !matches!(packet.id, 0x00 | 0x02 | 0x3f | 0x40 | 0x48) && !self.truncated.load(Ordering::Relaxed) {
            self.capture(Sample::Server(Packet { id: packet.id, body: packet.body.clone() }));
        }
    }

    pub fn client(&self, packet: &[u8]) {
        if matches!(packet.first(), Some(0x04..=0x06 | 0x0a | 0x0b)) && !self.truncated.load(Ordering::Relaxed) {
            self.capture(Sample::Client(packet.to_vec()));
        }
    }
}

pub fn start(dir: PathBuf, server: String) -> io::Result<(Sink, JoinHandle<()>)> {
    let (tx, rx) = mpsc::sync_channel(PACKETS);
    let truncated = Arc::new(AtomicBool::new(false));
    let status = Arc::clone(&truncated);
    let worker = thread::Builder::new().name("replay".into()).spawn(move || {
        if let Err(err) = archive(rx, dir, &server, &status) {
            eprintln!("Replay: {err}");
        }
    })?;
    Ok((Sink { tx, start: Instant::now(), truncated }, worker))
}

fn archive(rx: Receiver<(i32, Sample)>, dir: PathBuf, server: &str, truncated: &AtomicBool) -> Result<(), BoxErr> {
    let Ok((start, Sample::Login(login))) = rx.recv() else { return Ok(()) };
    let Ok((play_start, Sample::Server(join))) = rx.recv() else { return Ok(()) };
    if join.id != 0x01 {
        return Err("Replay: a sessão não começou com Join Game".into());
    }
    let date = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
    let mut player = RecordedPlayer::new(&login.body, &join.body)?;
    fs::create_dir_all(&dir)?;
    let stem = format!("mine-rs-{date}-{}", std::process::id());
    let temp = dir.join(format!("{stem}.mcpr.part"));
    let path = dir.join(format!("{stem}.mcpr"));
    let file = OpenOptions::new().create_new(true).write(true).open(&temp)?;
    let result = write_archive(file, rx, start, play_start, login, join, &mut player, date, server, truncated);
    if result.is_ok() {
        fs::rename(&temp, &path)?;
        let info = if truncated.load(Ordering::Relaxed) { " (parcial, fila de gravação cheia)" } else { "" };
        println!("Replay salvo{} em {}", info, path.display());
    } else {
        let _ = fs::remove_file(temp);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn write_archive(
    file: File, rx: Receiver<(i32, Sample)>, start: i32, play_start: i32, login: Packet, join: Packet,
    player: &mut RecordedPlayer, date: u64, server: &str, truncated: &AtomicBool,
) -> Result<(), BoxErr> {
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1))
        .large_file(true);
    zip.start_file("recording.tmcpr", options)?;
    frame(&mut zip, 0, login.id, &login.body)?;
    // O início de jogo é o primeiro instante da gravação; o tempo de login fica fora.
    let offset = start.max(play_start);
    let mut duration = 0;
    frame(&mut zip, duration, join.id, &join.body)?;
    for (at, sample) in rx {
        duration = duration.max(at.saturating_sub(offset));
        match sample {
            Sample::Server(p) => {
                frame(&mut zip, duration, p.id, &p.body)?;
                if let Some(body) = player.receive(&p) {
                    frame(&mut zip, duration, 0x0c, &body)?;
                }
            }
            Sample::Client(p) => {
                if let Some((id, body)) = player.sent(&p) {
                    frame(&mut zip, duration, id, &body)?;
                }
            }
            Sample::Login(_) => {}
        }
    }
    zip.start_file("metaData.json", options)?;
    serde_json::to_writer(&mut zip, &serde_json::json!({
        "singleplayer": false,
        "serverName": server,
        "duration": duration,
        "date": date,
        "mcversion": "1.8.9",
        "fileFormat": "MCPR",
        "fileFormatVersion": 14,
        "protocol": PROTOCOL_VERSION,
        "generator": "Minecraft-1.8.9-Rust",
        "selfId": if player.shown { player.id } else { -1 },
        "players": [player.uuid_text],
        "truncated": truncated.load(Ordering::Relaxed),
    }))?;
    zip.finish()?.into_inner()?;
    Ok(())
}

fn frame(out: &mut impl Write, time: i32, id: i32, body: &[u8]) -> io::Result<()> {
    // Os IDs do protocolo 47 são todos de um byte.
    out.write_all(&time.to_be_bytes())?;
    out.write_all(&(1 + body.len() as i32).to_be_bytes())?;
    out.write_all(&[id as u8])?;
    out.write_all(body)
}

struct RecordedPlayer {
    id: i32,
    uuid_text: String,
    uuid: u128,
    pos: [f64; 3],
    look: [f32; 2],
    spawned: bool,
    shown: bool,
    flags: u8,
}

impl RecordedPlayer {
    fn new(login: &[u8], join: &[u8]) -> Result<Self, BoxErr> {
        let uuid_text = Reader::new(login).string()?;
        let uuid = u128::from_str_radix(&uuid_text.replace('-', ""), 16)?;
        let id = Reader::new(join).i32()?;
        Ok(Self { id, uuid_text, uuid, pos: [0.0; 3], look: [0.0; 2], spawned: false, shown: false, flags: 0 })
    }

    fn receive(&mut self, packet: &Packet) -> Option<Vec<u8>> {
        if packet.id == 0x07 {
            self.spawned = false;
            self.flags = 0;
        } else if packet.id == 0x08 {
            let mut r = Reader::new(&packet.body);
            let pos = [r.f64().ok()?, r.f64().ok()?, r.f64().ok()?];
            let look = [r.f32().ok()?, r.f32().ok()?];
            let flags = r.u8().ok()?;
            for (i, v) in pos.into_iter().enumerate() {
                self.pos[i] = v + if flags & (1 << i) != 0 { self.pos[i] } else { 0.0 };
            }
            for (i, v) in look.into_iter().enumerate() {
                self.look[i] = v + if flags & (8 << i) != 0 { self.look[i] } else { 0.0 };
            }
            if !self.spawned {
                self.spawned = true;
                self.shown = true;
                let mut data = Vec::new();
                data.put_varint(self.id);
                data.extend_from_slice(&self.uuid.to_be_bytes());
                self.position(&mut data);
                data.put_u16(0);
                data.extend_from_slice(&[0, self.flags, 0x7f]);
                return Some(data);
            }
        }
        None
    }

    fn sent(&mut self, packet: &[u8]) -> Option<(i32, Vec<u8>)> {
        if !self.spawned {
            return None;
        }
        let mut r = Reader::new(packet);
        let kind = r.u8().ok()?;
        let mut data = Vec::new();
        data.put_varint(self.id);
        match kind {
            0x0a => {
                data.push(0); // S0B, balanço do braço.
                return Some((0x0b, data));
            }
            0x0b => {
                r.varint().ok()?;
                match r.varint().ok()? {
                    0 => self.flags |= 0x02,
                    1 => self.flags &= !0x02,
                    3 => self.flags |= 0x08,
                    4 => self.flags &= !0x08,
                    _ => return None,
                }
                data.extend_from_slice(&[0, self.flags, 0x7f]);
                return Some((0x1c, data));
            }
            _ => {}
        }
        if kind == 0x04 || kind == 0x06 {
            self.pos = [r.f64().ok()?, r.f64().ok()?, r.f64().ok()?];
        }
        if kind == 0x05 || kind == 0x06 {
            self.look = [r.f32().ok()?, r.f32().ok()?];
        }
        self.position(&mut data);
        data.push(r.u8().ok()?);
        Some((0x18, data))
    }

    fn position(&self, out: &mut Vec<u8>) {
        for v in self.pos {
            out.extend_from_slice(&((v * 32.0).floor() as i32).to_be_bytes());
        }
        for v in self.look {
            out.push((v * (256.0 / 360.0)) as i32 as u8);
        }
    }
}
