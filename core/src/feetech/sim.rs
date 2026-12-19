//! A simulated Feetech bus: servos with a register table that answer PING, READ, WRITE, SYNC_READ and SYNC_WRITE
//! like STS3215s, and move toward their goal while torque is on. Used by the tests and by `so101_probe --sim`.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::bus::Transport;
use super::protocol::{inst, packet, parse_status, reg, Parsed, BROADCAST};

#[derive(Clone, Debug)]
pub struct SimServo {
    pub regs: [u8; 0x50],
    /// Exact position in ticks (the register holds it rounded).
    pub pos: f64,
    /// Ticks per second while moving under torque.
    pub speed: f64,
    /// Fault injection: this servo stops answering.
    pub silent: bool,
}

impl SimServo {
    pub fn new(pos: u16) -> Self {
        let mut regs = [0u8; 0x50];
        regs[reg::MAX_ANGLE as usize..reg::MAX_ANGLE as usize + 2].copy_from_slice(&4095u16.to_le_bytes());
        regs[reg::PRESENT_VOLTAGE as usize] = 120;
        regs[reg::PRESENT_TEMPERATURE as usize] = 31;
        let mut s = Self { regs, pos: pos as f64, speed: 3000.0, silent: false };
        s.set_u16(reg::GOAL_POSITION, pos);
        s.sync_present();
        s
    }

    pub fn u16(&self, addr: u8) -> u16 {
        u16::from_le_bytes([self.regs[addr as usize], self.regs[addr as usize + 1]])
    }

    pub fn set_u16(&mut self, addr: u8, v: u16) {
        self.regs[addr as usize..addr as usize + 2].copy_from_slice(&v.to_le_bytes());
    }

    pub fn torque(&self) -> bool {
        self.regs[reg::TORQUE_ENABLE as usize] != 0
    }

    fn sync_present(&mut self) {
        let p = self.pos.round().clamp(0.0, 4095.0) as u16;
        self.set_u16(reg::PRESENT_POSITION, p);
    }

    fn step(&mut self, dt: f64) {
        if self.torque() {
            let lo = self.u16(reg::MIN_ANGLE) as f64;
            let hi = self.u16(reg::MAX_ANGLE) as f64;
            let goal = (self.u16(reg::GOAL_POSITION) as f64).clamp(lo, hi);
            let d = goal - self.pos;
            let max = self.speed * dt;
            self.pos += d.clamp(-max, max);
        }
        self.sync_present();
    }
}

#[derive(Debug, Default)]
pub struct SimState {
    pub servos: BTreeMap<u8, SimServo>,
    /// Every instruction packet received, for tests.
    pub sent: Vec<Vec<u8>>,
    /// The adapter echoes what it sends (some half-duplex boards do).
    pub echo: bool,
    out: VecDeque<u8>,
    last: Option<Instant>,
}

/// A handle to the simulated bus. Clones share the same servos, so a test can look inside while a driver runs.
#[derive(Clone, Debug, Default)]
pub struct SimBus(pub Arc<Mutex<SimState>>);

impl SimBus {
    pub fn with_servos(ids: &[u8], pos: u16) -> Self {
        let s = Self::default();
        {
            let mut st = s.0.lock().unwrap();
            for id in ids {
                st.servos.insert(*id, SimServo::new(pos));
            }
        }
        s
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, SimState> {
        self.0.lock().unwrap()
    }
}

impl SimState {
    fn advance(&mut self) {
        let now = Instant::now();
        let dt = self.last.map_or(0.0, |l| (now - l).as_secs_f64());
        self.last = Some(now);
        for s in self.servos.values_mut() {
            s.step(dt);
        }
    }

    fn reply(&mut self, id: u8, error: u8, data: &[u8]) {
        if self.servos.get(&id).is_some_and(|s| !s.silent) {
            self.out.extend(packet(id, error, data));
        }
    }

    fn handle(&mut self, id: u8, instruction: u8, p: &[u8]) {
        match instruction {
            inst::PING => self.reply(id, 0, &[]),
            inst::READ if p.len() == 2 => {
                if let Some(s) = self.servos.get(&id) {
                    let (a, n) = (p[0] as usize, p[1] as usize);
                    let data = s.regs[a..(a + n).min(s.regs.len())].to_vec();
                    self.reply(id, 0, &data);
                }
            }
            inst::WRITE if !p.is_empty() => {
                if let Some(s) = self.servos.get_mut(&id) {
                    let a = p[0] as usize;
                    s.regs[a..a + p.len() - 1].copy_from_slice(&p[1..]);
                    if id != BROADCAST {
                        self.reply(id, 0, &[]);
                    }
                }
            }
            inst::SYNC_WRITE if p.len() >= 2 => {
                let (a, n) = (p[0] as usize, p[1] as usize);
                for item in p[2..].chunks(n + 1) {
                    if item.len() == n + 1
                        && let Some(s) = self.servos.get_mut(&item[0]) {
                            s.regs[a..a + n].copy_from_slice(&item[1..]);
                        }
                }
            }
            inst::SYNC_READ if p.len() >= 2 => {
                let (a, n) = (p[0] as usize, p[1] as usize);
                for sid in p[2..].iter().copied() {
                    if let Some(s) = self.servos.get(&sid) {
                        let data = s.regs[a..(a + n).min(s.regs.len())].to_vec();
                        self.reply(sid, 0, &data);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Transport for SimBus {
    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut st = self.state();
        st.advance();
        st.sent.push(bytes.to_vec());
        if st.echo {
            st.out.extend(bytes.iter().copied());
        }
        // An instruction packet has the same framing as a status packet: [id, len, inst, params..].
        if let Parsed::Packet(p, _) = parse_status(bytes) {
            st.handle(p.id, p.error, &p.data);
        }
        Ok(())
    }

    fn recv(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let mut st = self.state();
        if st.out.is_empty() {
            drop(st);
            std::thread::sleep(timeout.min(Duration::from_micros(200)));
            return Ok(0);
        }
        let n = buf.len().min(st.out.len());
        for (i, b) in st.out.drain(..n).enumerate() {
            buf[i] = b;
        }
        Ok(n)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.state().out.clear();
        Ok(())
    }
}
