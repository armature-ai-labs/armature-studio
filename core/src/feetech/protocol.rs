//! The Feetech serial-bus protocol (STS/SCS servos such as the STS3215 in the SO-101, and the microDuck's bus),
//! ported from SO101 Studio's `hardware/feetech_protocol.py`.
//!
//! Instruction packet: `FF FF id len inst params.. checksum`, len = params + 2, checksum = !(id + len + inst +
//! params) & 0xFF. Status packet: `FF FF id len error data.. checksum`.

pub const BROADCAST: u8 = 0xFE;

pub mod inst {
    pub const PING: u8 = 0x01;
    pub const READ: u8 = 0x02;
    pub const WRITE: u8 = 0x03;
    pub const SYNC_READ: u8 = 0x82;
    pub const SYNC_WRITE: u8 = 0x83;
}

/// STS3215 registers used by the drivers.
pub mod reg {
    pub const MIN_ANGLE: u8 = 0x09; // 2 bytes, EEPROM
    pub const MAX_ANGLE: u8 = 0x0B; // 2 bytes, EEPROM
    pub const TORQUE_ENABLE: u8 = 0x28; // 1 byte
    pub const GOAL_POSITION: u8 = 0x2A; // 2 bytes, then goal time (2) and goal speed (2)
    pub const PRESENT_POSITION: u8 = 0x38; // 2 bytes
    pub const PRESENT_LOAD: u8 = 0x3C; // 2 bytes
    pub const PRESENT_VOLTAGE: u8 = 0x3E; // 1 byte, 0.1 V
    pub const PRESENT_TEMPERATURE: u8 = 0x3F; // 1 byte, degrees C
    /// Position, speed, load, voltage, temperature: one read per cycle.
    pub const STATE_LEN: u8 = PRESENT_TEMPERATURE + 1 - PRESENT_POSITION;
}

pub fn checksum(body: &[u8]) -> u8 {
    !body.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}

pub fn packet(id: u8, instruction: u8, params: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(params.len() + 6);
    p.extend_from_slice(&[0xFF, 0xFF, id, (params.len() + 2) as u8, instruction]);
    p.extend_from_slice(params);
    let c = checksum(&p[2..]);
    p.push(c);
    p
}

/// A servo's reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub id: u8,
    pub error: u8,
    pub data: Vec<u8>,
}

pub enum Parsed {
    /// A whole valid packet, and how many bytes of the buffer it used (including any junk before it).
    Packet(Status, usize),
    /// Not enough bytes yet.
    Incomplete,
    /// Drop this many bytes of junk and try again.
    Skip(usize),
}

/// Find the next status packet at the start of `buf`.
pub fn parse_status(buf: &[u8]) -> Parsed {
    let Some(start) = buf.windows(2).position(|w| w == [0xFF, 0xFF]) else {
        // Keep a trailing 0xFF: it may be half of the next header.
        let keep = usize::from(buf.last() == Some(&0xFF));
        return if buf.len() > keep { Parsed::Skip(buf.len() - keep) } else { Parsed::Incomplete };
    };
    if start > 0 {
        return Parsed::Skip(start);
    }
    // A third 0xFF is not an id (0xFF is never used): the header starts one byte later.
    if buf.len() >= 3 && buf[2] == 0xFF {
        return Parsed::Skip(1);
    }
    if buf.len() < 5 {
        return Parsed::Incomplete;
    }
    let len = buf[3] as usize;
    if len < 2 {
        return Parsed::Skip(2);
    }
    let total = 4 + len;
    if buf.len() < total {
        return Parsed::Incomplete;
    }
    if checksum(&buf[2..total - 1]) != buf[total - 1] {
        return Parsed::Skip(2);
    }
    Parsed::Packet(Status { id: buf[2], error: buf[4], data: buf[5..total - 1].to_vec() }, total)
}

pub fn u16_le(lo: u8, hi: u8) -> u16 {
    lo as u16 | (hi as u16) << 8
}

/// Feetech sign-magnitude values: the sign is one bit (bit 15 for positions, bit 10 for load).
pub fn sign_magnitude(raw: u16, sign_bit: u32) -> i32 {
    let mag = (raw & ((1u16 << sign_bit) - 1)) as i32;
    if raw & (1 << sign_bit) != 0 { -mag } else { mag }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_so101_studio() {
        // build_packet(1, INST_READ, [0x38, 2]) in SO101 Studio's feetech_protocol.py
        assert_eq!(packet(1, inst::READ, &[0x38, 2]), [0xFF, 0xFF, 0x01, 0x04, 0x02, 0x38, 0x02, 0xBE]);
        // packet_set_torque(6, True)
        assert_eq!(packet(6, inst::WRITE, &[0x28, 1]), [0xFF, 0xFF, 0x06, 0x04, 0x03, 0x28, 0x01, 0xC9]);
        assert_eq!(packet(1, inst::PING, &[]), [0xFF, 0xFF, 0x01, 0x02, 0x01, 0xFB]);
    }

    #[test]
    fn parses_replies_through_junk_and_split_reads() {
        let mut reply = vec![0x00, 0x13, 0xFF];
        let s = packet(3, 0x00, &[0x00, 0x08]); // id 3, error 0, data 00 08 (position 2048)
        reply.extend_from_slice(&s);
        let mut buf = Vec::new();
        let mut got = None;
        for b in reply {
            buf.push(b);
            loop {
                match parse_status(&buf) {
                    Parsed::Packet(st, n) => {
                        buf.drain(..n);
                        got = Some(st);
                    }
                    Parsed::Skip(n) => {
                        buf.drain(..n);
                        continue;
                    }
                    Parsed::Incomplete => {}
                }
                break;
            }
        }
        let st = got.unwrap();
        assert_eq!((st.id, st.error), (3, 0));
        assert_eq!(u16_le(st.data[0], st.data[1]), 2048);
    }

    #[test]
    fn rejects_bad_checksum() {
        let mut s = packet(3, 0x00, &[0x00, 0x08]);
        *s.last_mut().unwrap() ^= 0x55;
        assert!(matches!(parse_status(&s), Parsed::Skip(_)));
    }

    #[test]
    fn sign_magnitude_values() {
        assert_eq!(sign_magnitude(100, 10), 100);
        assert_eq!(sign_magnitude(100 | 1 << 10, 10), -100);
        assert_eq!(sign_magnitude(4095, 15), 4095);
        assert_eq!(sign_magnitude(5 | 1 << 15, 15), -5);
    }
}
