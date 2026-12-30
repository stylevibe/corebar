//! What Windows writes down about its night light. There is no public interface for it, so what is not fully understood
//! is left alone: a record with anything unknown in it gives `None`, and is never written.
//!
//! A record is Bond's Compact Binary: fields in the order of their numbers, each with its type in front.
const HEAD: &[u8] = &[0x43, 0x42, 1, 0, 0x0a, 2, 1, 0, 0x2a, 6];
const MIDDLE: &[u8] = &[0x2a, 0x2b, 0x0e];
const BODY: &[u8] = &[0x43, 0x42, 1, 0];
/// It is on when this field is there, whatever its value.
const ON: &[u8] = &[0x10, 0];
/// Somebody did it by hand, and no schedule.
const BY_HAND: &[u8] = &[0xd0, 10, 2];
const WHEN: &[u8] = &[0xc6, 20];

fn number(d: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for i in 0..10 {
        let (&b, rest) = d.split_first()?;
        *d = rest;
        n |= ((b & 127) as u64) << (7 * i);
        if b < 128 {
            return Some(n);
        }
    }
    None
}
fn put(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
/// Whether the next field is this one.
fn take(d: &mut &[u8], field: &[u8]) -> bool {
    d.strip_prefix(field).map(|rest| *d = rest).is_some()
}

/// The body both records share: whether it is on, by hand or by schedule, and when that was said.
fn body(d: &mut &[u8]) -> Option<bool> {
    let on = take(d, ON);
    take(d, BY_HAND);
    if take(d, WHEN) {
        number(d)?;
    }
    (*d == [0]).then_some(on)
}

/// When it was written, in seconds since 1970, and whether night light is on.
fn read(state: &[u8]) -> Option<(u64, bool)> {
    read_new(state).or_else(|| read_old(state))
}
/// The record Windows 11 writes: a Bond head with the time it was written, then the body.
fn read_new(state: &[u8]) -> Option<(u64, bool)> {
    let mut d = state.strip_prefix(HEAD)?;
    let written = number(&mut d)?;
    let (&size, rest) = d.strip_prefix(MIDDLE)?.strip_suffix(&[0; 3])?.split_first()?;
    let mut d = rest.strip_prefix(BODY).filter(|_| size < 128 && size as usize == rest.len())?;
    Some((written, body(&mut d)?))
}
/// The record Windows 10 writes, in the cache key instead of the current one: a version, the time it was
/// written as a Windows file time, four zeroes, then the same body. The time comes back in seconds, as above.
fn read_old(state: &[u8]) -> Option<(u64, bool)> {
    let rest = state.strip_prefix(&[2, 0, 0, 0])?;
    let (stamp, rest) = rest.split_at_checked(8)?;
    let mut d = rest.strip_prefix(&[0; 4])?.strip_prefix(BODY)?;
    let written = u64::from_le_bytes(stamp.try_into().ok()?) / 10_000_000;
    Some((written.checked_sub(11_644_473_600)?, body(&mut d)?))
}
/// Whether this is the record Windows 10 writes, which is written back in its own shape.
fn old(state: &[u8]) -> bool {
    read_new(state).is_none() && read_old(state).is_some()
}

pub fn on(state: &[u8]) -> Option<bool> {
    Some(read(state)?.1)
}
/// The record that switches it, as if done by hand. `now` is in seconds since 1970.
pub fn switched(state: &[u8], to: bool, now: u64) -> Option<Vec<u8>> {
    let (before, _) = read(state)?;
    let mut body = [BODY, if to { ON } else { &[] }, BY_HAND, WHEN].concat();
    // In steps of 100 nanoseconds since 1601.
    put(&mut body, (now + 11_644_473_600) * 10_000_000);
    body.push(0);
    if old(state) {
        // Windows 10 only looks at a record that is newer than the one before, as Windows 11 does.
        let stamp = (now.max(before.checked_add(1)?) + 11_644_473_600) * 10_000_000;
        let mut out = vec![2, 0, 0, 0];
        out.extend(stamp.to_le_bytes());
        out.extend([0; 4]);
        out.extend(body);
        return Some(out);
    }
    let mut out = HEAD.to_vec();
    // Windows only looks at a record that is newer than the one before.
    put(&mut out, now.max(before.checked_add(1)?));
    out.extend(MIDDLE);
    out.push(body.len() as u8);
    out.extend(body);
    out.extend([0; 3]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Written by Windows 11 25H2.
    const OFF: &[u8] = b"\x43\x42\x01\x00\x0a\x02\x01\x00\x2a\x06\x83\xbd\xbc\xd9\x06\x2a\x2b\x0e\x13\x43\x42\x01\x00\xd0\x0a\x02\xc6\x14\xdc\xaa\xe3\xb4\xc2\x9b\xe5\xee\x01\x00\x00\x00\x00";
    const WRITTEN: u64 = 1_798_250_115;

    #[test]
    fn it_can_be_switched() {
        assert_eq!(read(OFF), Some((WRITTEN, false)));
        let lit = switched(OFF, true, WRITTEN + 60).unwrap();
        assert_eq!(read(&lit), Some((WRITTEN + 60, true)));
        // Twice in the same second, and the second time still counts as newer.
        let off = switched(&lit, false, WRITTEN + 60).unwrap();
        assert_eq!(read(&off), Some((WRITTEN + 61, false)));
        // The same as Windows writes, but for the parts of a second.
        let again = switched(OFF, false, WRITTEN - 1).unwrap();
        assert_eq!((again.len(), &again[15..28], &again[32..]), (OFF.len(), &OFF[15..28], &OFF[32..]));
    }

    // Written by Windows 10, in the cache key: on, by hand.
    const OLD_ON: &[u8] = b"\x02\x00\x00\x00\x54\x83\x08\x4a\x03\xba\xd2\x01\x00\x00\x00\x00\x43\x42\x01\x00\x10\x00\xd0\x0a\x02\xc6\x14\xb8\x8e\x9d\xd0\xb4\xc0\xae\xe9\x01\x00";

    #[test]
    fn the_windows_10_record_is_read_and_switched() {
        assert_eq!(on(OLD_ON), Some(true));
        let off = switched(OLD_ON, false, 1_700_000_000).unwrap();
        assert_eq!(on(&off), Some(false));
        // Written back in the Windows 10 shape, newer than the record it replaces.
        assert_eq!(&off[..4], &[2, 0, 0, 0]);
        assert_eq!(read(&off).unwrap().0, 1_700_000_000);
        let on_again = switched(&off, true, 1_700_000_000).unwrap();
        assert_eq!(on(&on_again), Some(true));
        assert_eq!(read(&on_again).unwrap().0, 1_700_000_001, "the second time in one second still counts as newer");
        for n in 0..OLD_ON.len() {
            assert_eq!(on(&OLD_ON[..n]), None, "cut short at {n}");
        }
    }

    #[test]
    fn a_schedule_switches_without_a_hand() {
        let mut d = OFF.to_vec();
        d.drain(23..26);
        d[18] -= 3;
        assert_eq!(on(&d), Some(false));
        assert_eq!(on(&switched(&d, true, 0).unwrap()), Some(true));
    }

    #[test]
    fn what_is_not_understood_is_not_touched() {
        for n in 0..OFF.len() {
            assert_eq!(on(&OFF[..n]), None);
            let mut wrong = OFF.to_vec();
            for b in 0..=255 {
                wrong[n] = b;
                assert_eq!(on(&wrong).is_some(), switched(&wrong, true, 0).is_some());
            }
        }
        // One more field, and one with another value.
        let mut more = OFF.to_vec();
        more.splice(23..23, [0x30, 5]);
        more[18] += 2;
        assert_eq!(switched(&more, true, 0), None);
        let mut other = OFF.to_vec();
        other[25] = 1;
        assert_eq!(switched(&other, true, 0), None);
    }
}
