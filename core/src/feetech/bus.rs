//! One Feetech bus: send instructions, collect replies, with timeouts. The wire is behind [`Transport`], so the same
//! code runs on a USB serial adapter ([`SerialTransport`]) or the simulated bus in tests ([`super::sim::SimBus`]).

use std::io;
use std::time::{Duration, Instant};

use super::protocol::{inst, packet, parse_status, Parsed, Status, BROADCAST};

/// The wire under a bus.
pub trait Transport: Send {
    fn send(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Read whatever arrives within `timeout` into `buf`; `Ok(0)` when nothing came.
    fn recv(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize>;
    /// Drop anything still waiting to be read.
    fn clear(&mut self) -> io::Result<()>;
}

#[derive(Debug, thiserror::Error)]
pub enum BusError {
    #[error("serial: {0}")]
    Io(#[from] io::Error),
    #[error("no reply from servo {0}")]
    NoReply(u8),
    #[error("servo {id} sent {got} bytes, expected {want}")]
    Short { id: u8, got: usize, want: usize },
}

pub struct FeetechBus<T: Transport> {
    wire: T,
    /// How long to wait for one servo's reply (SO101 Studio: 8 ms).
    pub reply_timeout: Duration,
    rx: Vec<u8>,
}

impl<T: Transport> FeetechBus<T> {
    pub fn new(wire: T) -> Self {
        Self { wire, reply_timeout: Duration::from_millis(8), rx: Vec::with_capacity(512) }
    }

    pub fn wire_mut(&mut self) -> &mut T {
        &mut self.wire
    }

    /// Send one instruction and collect a reply from each id in `from`, in any order, until all came or the time
    /// runs out. Our own packet echoed back by a half-duplex adapter is skipped.
    fn exchange(&mut self, pkt: &[u8], from: &[u8], timeout: Duration) -> io::Result<Vec<Option<Status>>> {
        self.wire.clear()?;
        self.rx.clear();
        self.wire.send(pkt)?;
        let mut out: Vec<Option<Status>> = vec![None; from.len()];
        if from.is_empty() {
            return Ok(out);
        }
        let mut left = from.len();
        let mut echo_checked = false;
        let deadline = Instant::now() + timeout;
        let mut chunk = [0u8; 256];
        loop {
            // Parse what we have.
            loop {
                if !echo_checked && self.rx.len() >= pkt.len() {
                    echo_checked = true;
                    if self.rx[..pkt.len()] == *pkt {
                        self.rx.drain(..pkt.len());
                    }
                }
                match parse_status(&self.rx) {
                    Parsed::Packet(st, n) => {
                        self.rx.drain(..n);
                        if let Some(i) = from.iter().position(|id| *id == st.id)
                            && out[i].is_none() {
                                out[i] = Some(st);
                                left -= 1;
                            }
                    }
                    Parsed::Skip(n) => {
                        self.rx.drain(..n);
                    }
                    Parsed::Incomplete => break,
                }
            }
            if left == 0 {
                return Ok(out);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(out);
            }
            let n = self.wire.recv(&mut chunk, deadline - now)?;
            self.rx.extend_from_slice(&chunk[..n]);
        }
    }

    fn one(&mut self, id: u8, pkt: Vec<u8>) -> Result<Status, BusError> {
        let t = self.reply_timeout;
        self.exchange(&pkt, &[id], t)?.pop().flatten().ok_or(BusError::NoReply(id))
    }

    pub fn ping(&mut self, id: u8) -> Result<bool, BusError> {
        match self.one(id, packet(id, inst::PING, &[])) {
            Ok(_) => Ok(true),
            Err(BusError::NoReply(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn read(&mut self, id: u8, addr: u8, len: u8) -> Result<Status, BusError> {
        let st = self.one(id, packet(id, inst::READ, &[addr, len]))?;
        if st.data.len() < len as usize {
            return Err(BusError::Short { id, got: st.data.len(), want: len as usize });
        }
        Ok(st)
    }

    /// Write and wait for the servo's acknowledgement.
    pub fn write(&mut self, id: u8, addr: u8, data: &[u8]) -> Result<Status, BusError> {
        let mut params = vec![addr];
        params.extend_from_slice(data);
        self.one(id, packet(id, inst::WRITE, &params))
    }

    /// One packet, the same register block to many servos, no replies.
    pub fn sync_write(&mut self, addr: u8, len: u8, items: &[(u8, Vec<u8>)]) -> Result<(), BusError> {
        let mut params = vec![addr, len];
        for (id, data) in items {
            debug_assert_eq!(data.len(), len as usize);
            params.push(*id);
            params.extend_from_slice(data);
        }
        self.exchange(&packet(BROADCAST, inst::SYNC_WRITE, &params), &[], Duration::ZERO)?;
        Ok(())
    }

    /// One packet asks every servo in `ids` for the same block; each answers in turn. Missing or short replies are
    /// `None`, so the caller can retry those one by one.
    pub fn sync_read(&mut self, addr: u8, len: u8, ids: &[u8]) -> Result<Vec<Option<Status>>, BusError> {
        let mut params = vec![addr, len];
        params.extend_from_slice(ids);
        let timeout = self.reply_timeout + Duration::from_micros(400) * ids.len() as u32;
        let got = self.exchange(&packet(BROADCAST, inst::SYNC_READ, &params), ids, timeout)?;
        Ok(got.into_iter().map(|s| s.filter(|s| s.data.len() >= len as usize)).collect())
    }
}

/// A USB serial adapter (the SO-101's Waveshare or Feetech board, CH343 and similar).
pub struct SerialTransport {
    port: Box<dyn serialport::SerialPort>,
}

impl SerialTransport {
    pub fn open(path: &str, baud: u32) -> io::Result<Self> {
        let port = serialport::new(path, baud).timeout(Duration::from_millis(1)).open().map_err(io::Error::other)?;
        Ok(Self { port })
    }
}

impl Transport for SerialTransport {
    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.port.write_all(bytes)?;
        self.port.flush()
    }

    fn recv(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.port.set_timeout(timeout.max(Duration::from_micros(200))).map_err(io::Error::other)?;
        match self.port.read(buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(0),
            Err(e) => Err(e),
        }
    }

    fn clear(&mut self) -> io::Result<()> {
        self.port.clear(serialport::ClearBuffer::Input).map_err(io::Error::other)
    }
}

/// A USB serial port and what the system knows about it. Nicknames are tied to `serial_number`, not the path.
#[derive(Clone, Debug, serde::Serialize)]
pub struct PortInfo {
    pub path: String,
    pub serial_number: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub vid_pid: Option<(u16, u16)>,
}

/// USB serial ports. On macOS each adapter appears twice (cu. and tty.); only the cu. one is listed.
pub fn usb_ports() -> io::Result<Vec<PortInfo>> {
    let mut out = Vec::new();
    for p in serialport::available_ports().map_err(io::Error::other)? {
        if p.port_name.starts_with("/dev/tty.") {
            continue;
        }
        if let serialport::SerialPortType::UsbPort(u) = p.port_type {
            out.push(PortInfo {
                path: p.port_name,
                serial_number: u.serial_number,
                manufacturer: u.manufacturer,
                product: u.product,
                vid_pid: Some((u.vid, u.pid)),
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}
