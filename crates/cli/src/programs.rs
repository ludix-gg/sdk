//! What a file's first bytes say about it: a program (for Windows, Mac or Linux) or a script. For Mac programs also the
//! processors they run on and whether they are signed. Nothing here runs or trusts a file.

use std::io::{self, Read};

/// A Mac program or library (Mach-O).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mac {
    pub arm64: bool,
    pub x64: bool,
    /// Can be started by itself; otherwise a library or plug-in.
    pub starts: bool,
    /// Has code for Apple silicon without a signature. macOS doesn't run that.
    pub unsigned_arm64: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Program {
    #[default]
    None,
    Script,
    Windows,
    Linux {
        /// For the processors our Linux players have. An ARM program isn't.
        x86: bool,
    },
    Mac(Mac),
}

impl Program {
    /// Whether a Mac or Linux build marks the file as one that may be run.
    pub fn may_run(self) -> bool {
        matches!(
            self,
            Program::Script | Program::Linux { .. } | Program::Mac(_)
        )
    }
}

const ARM64: u32 = 0x0100_000c;
const X64: u32 = 0x0100_0007;
const CODE_SIGNATURE: u32 = 0x1d;
/// A Java class starts like a universal Mac program; its next number is the class version, 45 or more.
const MAX_SLICES: u32 = 20;
/// More than any real program's list of load commands.
const MAX_COMMANDS: u32 = 1024 * 1024;

/// Reads only as far as needed: the first bytes of most files, and up to the last part of a universal Mac program.
pub fn read(mut r: impl Read) -> io::Result<Program> {
    let mut head = Vec::new();
    r.by_ref().take(8).read_to_end(&mut head)?;
    Ok(match head.as_slice() {
        [b'#', b'!', rest @ ..] if rest.iter().find(|c| **c != b' ') == Some(&b'/') => {
            Program::Script
        }
        [b'M', b'Z', ..] => Program::Windows,
        [0x7f, b'E', b'L', b'F', _, order, ..] => {
            let machine = bytes(&mut r, 12)?.map(|b| match order {
                2 => u16::from_be_bytes([b[10], b[11]]),
                _ => u16::from_le_bytes([b[10], b[11]]),
            });
            Program::Linux {
                x86: matches!(machine, None | Some(3 | 62)),
            }
        }
        [0xca, 0xfe, 0xba, b @ (0xbe | 0xbf), count @ ..] if count.len() == 4 => {
            let count = u32::from_be_bytes(count.try_into().unwrap());
            if count == 0 || count >= MAX_SLICES {
                return Ok(Program::None);
            }
            universal(r, count, *b == 0xbf)?.map_or(Program::None, Program::Mac)
        }
        [0xce | 0xcf, 0xfa, 0xed, 0xfe, ..] | [0xfe, 0xed, 0xfa, 0xce | 0xcf, ..] => {
            match slice(io::Cursor::new(&head).chain(r))? {
                Some(mac) => Program::Mac(mac),
                None => Program::None,
            }
        }
        _ => Program::None,
    })
}

/// Exactly `n` bytes, or `None` when the file ends before.
fn bytes(r: &mut impl Read, n: usize) -> io::Result<Option<Vec<u8>>> {
    let mut v = Vec::new();
    r.by_ref().take(n as u64).read_to_end(&mut v)?;
    Ok((v.len() == n).then_some(v))
}

/// The slices of a universal program, read in the order they lie in the file. `r` is just past the count.
fn universal(mut r: impl Read, count: u32, wide: bool) -> io::Result<Option<Mac>> {
    let entry = if wide { 32 } else { 20 };
    let Some(list) = bytes(&mut r, count as usize * entry)? else {
        return Ok(None);
    };
    let mut offsets: Vec<u64> = (list.chunks(entry))
        .map(|e| match wide {
            true => u64::from_be_bytes(e[8..16].try_into().unwrap()),
            false => u32::from_be_bytes(e[8..12].try_into().unwrap()).into(),
        })
        .collect();
    offsets.sort();
    let mut at = 8 + list.len() as u64;
    let mut all: Option<Mac> = None;
    for offset in offsets {
        let Some(gap) = offset.checked_sub(at) else {
            return Ok(None);
        };
        io::copy(&mut r.by_ref().take(gap), &mut io::sink())?;
        let mut counted = Counted { r: &mut r, read: 0 };
        let found = slice(&mut counted)?;
        at = offset + counted.read;
        if let Some(m) = found {
            let a = all.get_or_insert_default();
            a.arm64 |= m.arm64;
            a.x64 |= m.x64;
            a.starts |= m.starts;
            a.unsigned_arm64 |= m.unsigned_arm64;
        }
    }
    Ok(all)
}

struct Counted<R> {
    r: R,
    read: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.r.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

/// One processor's program. `None` for what never runs by itself or inside another (object files, debug symbols), and
/// for a file that ends too early.
fn slice(mut r: impl Read) -> io::Result<Option<Mac>> {
    let Some(h) = bytes(&mut r, 28)? else {
        return Ok(None);
    };
    let little = h[0] == 0xce || h[0] == 0xcf;
    let wide = h[0] == 0xcf || h[3] == 0xcf;
    let num = |b: &[u8]| -> u32 {
        let b = b[..4].try_into().unwrap();
        match little {
            true => u32::from_le_bytes(b),
            false => u32::from_be_bytes(b),
        }
    };
    if !matches!(num(&h), 0xfeed_face | 0xfeed_facf) {
        return Ok(None);
    }
    let (cpu, kind, commands) = (num(&h[4..]), num(&h[12..]), num(&h[20..]));
    let starts = kind == 2;
    if !starts && kind != 6 && kind != 8 {
        return Ok(None); // neither a program, a library nor a plug-in
    }
    if wide && bytes(&mut r, 4)?.is_none() || commands > MAX_COMMANDS {
        return Ok(None);
    }
    let Some(list) = bytes(&mut r, commands as usize)? else {
        return Ok(None);
    };
    let mut signed = false;
    let mut rest = list.as_slice();
    while rest.len() >= 8 {
        signed |= num(rest) == CODE_SIGNATURE;
        let size = num(&rest[4..]) as usize;
        if size < 8 || size > rest.len() {
            break;
        }
        rest = &rest[size..];
    }
    Ok(Some(Mac {
        arm64: cpu == ARM64,
        x64: cpu == X64,
        starts,
        unsigned_arm64: cpu == ARM64 && !signed,
    }))
}

/// Small made-up programs for tests.
#[doc(hidden)]
pub mod sample {
    use super::*;

    /// A 64-bit Mac program of the file type `kind` (2: a program, 6: a library, 1: an object file).
    pub fn mac(cpu: u32, kind: u32, signed: bool) -> Vec<u8> {
        let mut commands = vec![0x1b_u32, 24, 0, 0, 0, 0]; // LC_UUID
        if signed {
            commands.extend([CODE_SIGNATURE, 16, 0, 0]);
        }
        let size = commands.len() as u32 * 4;
        [
            0xfeed_facf,
            cpu,
            0,
            kind,
            if signed { 2 } else { 1 },
            size,
            0,
            0,
        ]
        .into_iter()
        .chain(commands)
        .flat_map(u32::to_le_bytes)
        .collect()
    }

    pub fn arm64() -> Vec<u8> {
        mac(ARM64, 2, true)
    }

    pub fn x64() -> Vec<u8> {
        mac(X64, 2, true)
    }

    /// `slices` joined as `lipo` does.
    pub fn universal(slices: &[Vec<u8>]) -> Vec<u8> {
        let mut out: Vec<u8> = [0xcafe_babe_u32, slices.len() as u32]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        let mut offset = 4096_u32;
        for s in slices {
            out.extend(&s[4..8].iter().rev().copied().collect::<Vec<_>>()); // the processor, big-endian here
            for n in [0, offset, s.len() as u32, 12] {
                out.extend(n.to_be_bytes());
            }
            offset += 4096;
        }
        for s in slices {
            out.resize(out.len().next_multiple_of(4096), 0);
            out.extend(s);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(b: &[u8]) -> Program {
        read(b).unwrap()
    }

    fn mac(b: &[u8]) -> Mac {
        match kind(b) {
            Program::Mac(m) => m,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn first_bytes_of_each_kind() {
        for (bytes, want) in [
            (&b""[..], Program::None),
            (b"#", Program::None),
            (b"#!/bin/sh\n", Program::Script),
            (b"#! /usr/bin/env python3\n", Program::Script),
            (b"#![allow(dead_code)]", Program::None),
            (b"# Title", Program::None),
            (b"MZ\x90", Program::Windows),
            (b"\x7fELF\x02\x01\x01", Program::Linux { x86: true }),
            (
                b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x03\0\x3e\0",
                Program::Linux { x86: true },
            ),
            (
                b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x03\0\xb7\0",
                Program::Linux { x86: false },
            ),
            (b"\x7fEL", Program::None),
            (b"\xca\xfe\xba\xbe\0\0\0\x34\0\x1d", Program::None), // a Java 8 class
            (b"\xca\xfe\xba\xbe", Program::None),
        ] {
            assert_eq!(kind(bytes), want, "{bytes:?}");
        }
        assert!(!Program::Windows.may_run() && Program::Script.may_run());
    }

    #[test]
    fn mac_programs() {
        let arm = mac(&sample::arm64());
        assert_eq!((arm.arm64, arm.x64, arm.starts), (true, false, true));
        assert!(!arm.unsigned_arm64);
        assert!(mac(&sample::mac(ARM64, 2, false)).unsigned_arm64);
        let intel = mac(&sample::mac(X64, 2, false));
        assert_eq!((intel.x64, intel.unsigned_arm64), (true, false));
        assert!(!mac(&sample::mac(ARM64, 6, true)).starts, "a library");
        assert_eq!(kind(&sample::mac(ARM64, 1, false)), Program::None);
        // An old PowerPC program: the other byte order.
        let ppc: Vec<u8> = [0xfeed_face_u32, 18, 0, 2, 0, 0, 0]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        assert_eq!(
            mac(&ppc),
            Mac {
                starts: true,
                ..Mac::default()
            }
        );
    }

    #[test]
    fn universal_mac_programs() {
        let both = sample::universal(&[sample::x64(), sample::arm64()]);
        let m = mac(&both);
        assert!(m.arm64 && m.x64 && m.starts && !m.unsigned_arm64);
        let half_signed = sample::universal(&[sample::x64(), sample::mac(ARM64, 2, false)]);
        assert!(mac(&half_signed).unsigned_arm64);
        for end in 0..both.len() {
            read(&both[..end]).unwrap(); // cut off anywhere: an answer, no panic
        }
    }
}
