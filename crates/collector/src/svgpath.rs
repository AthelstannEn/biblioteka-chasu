//! Мінімальний розбір SVG-контурів із дизайну (M L H V Q C Z, абсолютні й відносні).

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

fn numbers(s: &str) -> Vec<(usize, f32)> {
    // Повертає (позиція, число); команди — окремі літери.
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'-' || c == b'+' || c == b'.' || c.is_ascii_digit() {
            let start = i;
            i += 1;
            let mut seen_dot = c == b'.';
            while i < b.len() {
                let d = b[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == b'.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else if (d == b'e' || d == b'E') && i + 1 < b.len() {
                    i += 1;
                    if b[i] == b'-' || b[i] == b'+' {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            if let Ok(v) = s[start..i].parse::<f32>() {
                out.push((start, v));
            }
        } else {
            i += 1;
        }
    }
    out
}

pub fn parse(d: &str) -> Vec<Cmd> {
    // Розбиваємо на (команда, числа).
    let mut groups: Vec<(char, Vec<f32>)> = Vec::new();
    let mut cur: Option<(char, usize)> = None;
    let bytes = d.as_bytes();
    let mut starts: Vec<(usize, char)> = Vec::new();
    for (i, &c) in bytes.iter().enumerate() {
        if c.is_ascii_alphabetic() && c != b'e' && c != b'E' {
            starts.push((i, c as char));
        }
    }
    for (k, &(pos, c)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map_or(d.len(), |x| x.0);
        let nums = numbers(&d[pos + 1..end]).into_iter().map(|x| x.1).collect();
        groups.push((c, nums));
        cur = Some((c, pos));
    }
    let _ = cur;

    let mut out = Vec::new();
    let (mut x, mut y) = (0f32, 0f32);
    let (mut sx, mut sy) = (0f32, 0f32);
    for (c, n) in groups {
        let rel = c.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match c.to_ascii_uppercase() {
            'M' => {
                for (k, p) in n.as_chunks::<2>().0.iter().enumerate() {
                    let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
                    x = ox + p[0];
                    y = oy + p[1];
                    if k == 0 {
                        sx = x;
                        sy = y;
                        out.push(Cmd::Move(x, y));
                    } else {
                        out.push(Cmd::Line(x, y));
                    }
                }
            }
            'L' => {
                for p in n.as_chunks::<2>().0 {
                    let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
                    x = ox + p[0];
                    y = oy + p[1];
                    out.push(Cmd::Line(x, y));
                }
            }
            'H' => {
                for v in &n {
                    x = if rel { x + v } else { *v };
                    out.push(Cmd::Line(x, y));
                }
            }
            'V' => {
                for v in &n {
                    y = if rel { y + v } else { *v };
                    out.push(Cmd::Line(x, y));
                }
            }
            'Q' => {
                for p in n.as_chunks::<4>().0 {
                    let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
                    let q = Cmd::Quad(ox + p[0], oy + p[1], ox + p[2], oy + p[3]);
                    x = ox + p[2];
                    y = oy + p[3];
                    out.push(q);
                }
            }
            'C' => {
                for p in n.as_chunks::<6>().0 {
                    let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
                    out.push(Cmd::Cubic(ox + p[0], oy + p[1], ox + p[2], oy + p[3], ox + p[4], oy + p[5]));
                    x = ox + p[4];
                    y = oy + p[5];
                }
            }
            'Z' => {
                out.push(Cmd::Close);
                x = sx;
                y = sy;
            }
            _ => {}
        }
        let _ = (ox, oy);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_design_paths() {
        assert_eq!(
            parse("M5 3l12 7-12 7z"),
            vec![Cmd::Move(5.0, 3.0), Cmd::Line(17.0, 10.0), Cmd::Line(5.0, 17.0), Cmd::Close]
        );
        assert_eq!(
            parse("M-6 -50v6M9 -50v6"),
            vec![Cmd::Move(-6.0, -50.0), Cmd::Line(-6.0, -44.0), Cmd::Move(9.0, -50.0), Cmd::Line(9.0, -44.0)]
        );
        assert_eq!(parse("M-28 -15q3 3 6 0"), vec![Cmd::Move(-28.0, -15.0), Cmd::Quad(-25.0, -12.0, -22.0, -15.0)]);
        let p = parse("M4 3h4v14H4zM12 3h4v14h-4z");
        assert_eq!(p.len(), 10);
        assert_eq!(p[7], Cmd::Line(16.0, 17.0));
        assert_eq!(p[8], Cmd::Line(12.0, 17.0));
        assert_eq!(parse("M-34 -4Q-36 -32 0 -33Q36 -32 35 -6Q30 8 0 8Q-30 8 -34 -4z").len(), 6);
    }
}
