//! Fractional-index z-order keys: strings that sort in draw order, and a new key can always be
//! made between two others without renumbering anything. Port of the algorithm in
//! rocicorp/fractional-indexing (CC0), base 62: an integer part whose first character encodes
//! its length (so appending grows keys only logarithmically), then a fraction.

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const ZERO: u8 = b'0';
const SMALLEST_INTEGER: &str = "A00000000000000000000000000";
pub const FIRST: &str = "a0";

fn digit_index(c: u8) -> usize {
    DIGITS.iter().position(|&d| d == c).expect("base-62 digit")
}

fn integer_length(head: u8) -> usize {
    match head {
        b'a'..=b'z' => (head - b'a') as usize + 2,
        b'A'..=b'Z' => (b'Z' - head) as usize + 2,
        _ => panic!("invalid order key head {}", head as char),
    }
}

fn integer_part(key: &str) -> &str {
    let len = integer_length(key.as_bytes()[0]);
    &key[..len.min(key.len())]
}

fn midpoint(a: &str, b: Option<&str>) -> String {
    let a = a.as_bytes();
    if let Some(b) = b {
        let b = b.as_bytes();
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(ZERO) == b[n] {
            n += 1;
        }
        if n > 0 {
            let head = std::str::from_utf8(&b[..n]).unwrap();
            let rest_a = std::str::from_utf8(if n < a.len() { &a[n..] } else { &[] }).unwrap();
            let rest_b = std::str::from_utf8(&b[n..]).unwrap();
            return format!("{head}{}", midpoint(rest_a, Some(rest_b)));
        }
    }
    let da = a.first().map(|&c| digit_index(c)).unwrap_or(0);
    let db = b.map(|b| digit_index(b.as_bytes()[0])).unwrap_or(DIGITS.len());
    if db - da > 1 {
        let mid = ((da + db) as f64 * 0.5).round() as usize;
        (DIGITS[mid] as char).to_string()
    } else if let Some(b) = b.filter(|b| b.len() > 1) {
        b[..1].to_string()
    } else {
        let rest = std::str::from_utf8(if a.len() > 1 { &a[1..] } else { &[] }).unwrap();
        format!("{}{}", DIGITS[da] as char, midpoint(rest, None))
    }
}

fn increment_integer(x: &str) -> Option<String> {
    let bytes = x.as_bytes();
    let head = bytes[0];
    let mut digs: Vec<u8> = bytes[1..].to_vec();
    let mut carry = true;
    for i in (0..digs.len()).rev() {
        if !carry {
            break;
        }
        let d = digit_index(digs[i]) + 1;
        if d == DIGITS.len() {
            digs[i] = ZERO;
        } else {
            digs[i] = DIGITS[d];
            carry = false;
        }
    }
    if carry {
        if head == b'Z' {
            return Some("a0".into());
        }
        if head == b'z' {
            return None;
        }
        let h = head + 1;
        if h > b'a' {
            digs.push(ZERO);
        } else {
            digs.pop();
        }
        return Some(format!("{}{}", h as char, String::from_utf8(digs).unwrap()));
    }
    Some(format!("{}{}", head as char, String::from_utf8(digs).unwrap()))
}

fn decrement_integer(x: &str) -> Option<String> {
    let bytes = x.as_bytes();
    let head = bytes[0];
    let mut digs: Vec<u8> = bytes[1..].to_vec();
    let mut borrow = true;
    for i in (0..digs.len()).rev() {
        if !borrow {
            break;
        }
        let d = digit_index(digs[i]);
        if d == 0 {
            digs[i] = *DIGITS.last().unwrap();
        } else {
            digs[i] = DIGITS[d - 1];
            borrow = false;
        }
    }
    if borrow {
        if head == b'a' {
            return Some(format!("Z{}", *DIGITS.last().unwrap() as char));
        }
        if head == b'A' {
            return None;
        }
        let h = head - 1;
        if h < b'Z' {
            digs.push(*DIGITS.last().unwrap());
        } else {
            digs.pop();
        }
        return Some(format!("{}{}", h as char, String::from_utf8(digs).unwrap()));
    }
    Some(format!("{}{}", head as char, String::from_utf8(digs).unwrap()))
}

/// A key that sorts strictly between `a` and `b` (either may be open).
pub fn key_between(a: Option<&str>, b: Option<&str>) -> String {
    match (a, b) {
        (None, None) => FIRST.into(),
        (None, Some(b)) => {
            let ib = integer_part(b);
            let fb = &b[ib.len()..];
            if ib == SMALLEST_INTEGER {
                return format!("{ib}{}", midpoint("", Some(fb)));
            }
            if ib < b {
                return ib.to_string();
            }
            decrement_integer(ib).expect("cannot decrement any more")
        }
        (Some(a), None) => {
            let ia = integer_part(a);
            let fa = &a[ia.len()..];
            match increment_integer(ia) {
                Some(i) => i,
                None => format!("{ia}{}", midpoint(fa, None)),
            }
        }
        (Some(a), Some(b)) => {
            assert!(a < b, "key_between: {a} >= {b}");
            let ia = integer_part(a);
            let fa = &a[ia.len()..];
            let ib = integer_part(b);
            let fb = &b[ib.len()..];
            if ia == ib {
                return format!("{ia}{}", midpoint(fa, Some(fb)));
            }
            let i = increment_integer(ia).expect("cannot increment any more");
            if i.as_str() < b {
                return i;
            }
            format!("{ia}{}", midpoint(fa, None))
        }
    }
}

/// `n` keys in order, all between `a` and `b`.
pub fn n_keys_between(a: Option<&str>, b: Option<&str>, n: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(n);
    let mut prev = a.map(str::to_string);
    for _ in 0..n {
        let k = key_between(prev.as_deref(), b);
        prev = Some(k.clone());
        out.push(k);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        assert_eq!(key_between(None, None), "a0");
        assert_eq!(key_between(Some("a0"), None), "a1");
        assert_eq!(key_between(None, Some("a0")), "Zz");
        assert_eq!(key_between(Some("a0"), Some("a1")), "a0V");
        assert_eq!(key_between(Some("a1"), Some("a2")), "a1V");
        assert_eq!(key_between(Some("az"), None), "b00");
    }

    #[test]
    fn appending_stays_short() {
        let keys = n_keys_between(None, None, 10_000);
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert!(keys.last().unwrap().len() <= 4, "{}", keys.last().unwrap());
    }

    #[test]
    fn inserting_between_always_works() {
        let mut lo = "a0".to_string();
        let hi = "a1".to_string();
        for _ in 0..200 {
            let k = key_between(Some(&lo), Some(&hi));
            assert!(lo < k && k < hi);
            lo = k;
        }
        let mut hi = "a1".to_string();
        for _ in 0..200 {
            let k = key_between(None, Some(&hi));
            assert!(k < hi);
            hi = k;
        }
    }
}
