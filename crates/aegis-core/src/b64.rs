//! Standard Base64. Used for one screenshot, then dropped.

pub fn encode(input: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut index = 0;
    while index + 3 <= input.len() {
        let n = ((input[index] as u32) << 16) | ((input[index + 1] as u32) << 8) | input[index + 2] as u32;
        push4(&mut out, TABLE, n, 4);
        index += 3;
    }
    let rest = input.len() - index;
    if rest == 1 {
        let n = (input[index] as u32) << 16;
        push4(&mut out, TABLE, n, 2);
        out.push('=');
        out.push('=');
    } else if rest == 2 {
        let n = ((input[index] as u32) << 16) | ((input[index + 1] as u32) << 8);
        push4(&mut out, TABLE, n, 3);
        out.push('=');
    }
    out
}

fn push4(out: &mut String, table: &[u8], n: u32, count: usize) {
    let shifts = [18, 12, 6, 0];
    for shift in shifts.into_iter().take(count) {
        out.push(table[((n >> shift) & 63) as usize] as char);
    }
}

pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    let mut cleaned = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        cleaned.push(ch);
    }
    if cleaned.len() % 4 != 0 {
        return Err("Screenshot encoding is incomplete.".into());
    }
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    let bytes = cleaned.as_bytes();
    for chunk in bytes.chunks(4) {
        let (a, b, c, d) = (chunk[0], chunk[1], chunk[2], chunk[3]);
        let av = val(a)?;
        let bv = val(b)?;
        let n = (av << 18) | (bv << 12) | (if c == b'=' { 0 } else { val(c)? } << 6) | if d == b'=' { 0 } else { val(d)? };
        out.push((n >> 16) as u8);
        if c != b'=' {
            out.push((n >> 8) as u8);
        }
        if d != b'=' {
            out.push(n as u8);
        }
    }
    Ok(out)
}

fn val(byte: u8) -> Result<u32, String> {
    let value = match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return Err("Screenshot encoding is not valid.".into()),
    };
    Ok(u32::from(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let raw = b"A.E.G.I.S. screenshot";
        let encoded = encode(raw);
        assert_eq!(decode(&encoded).unwrap(), raw);
    }
}
