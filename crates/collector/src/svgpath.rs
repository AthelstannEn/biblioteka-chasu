//! Мінімальний розбір SVG-контурів із дизайну (M L H V Q C A Z, абсолютні й відносні).
//! Дуги (A) перетворюються на кубічні криві, як радить специфікація SVG (додаток F.6).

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
            'A' => {
                for p in n.as_chunks::<7>().0 {
                    let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
                    let (ex, ey) = (ox + p[5], oy + p[6]);
                    arc(&mut out, (x, y), (p[0], p[1]), p[2], p[3] != 0.0, p[4] != 0.0, (ex, ey));
                    x = ex;
                    y = ey;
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

/// Дуга еліпса від `a` до `b` кубічними кривими (не більше чверті оберту на криву).
fn arc(out: &mut Vec<Cmd>, a: (f32, f32), r: (f32, f32), rot_deg: f32, large: bool, sweep: bool, b: (f32, f32)) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (mut rx, mut ry) = (r.0.abs(), r.1.abs());
    if a == b {
        return;
    }
    if rx == 0.0 || ry == 0.0 {
        out.push(Cmd::Line(b.0, b.1));
        return;
    }
    let (sin, cos) = rot_deg.to_radians().sin_cos();
    let (dx, dy) = ((a.0 - b.0) / 2.0, (a.1 - b.1) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    // Замалий радіус збільшується, щоб дуга дотягнулася (F.6.6).
    let l = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if l > 1.0 {
        rx *= l.sqrt();
        ry *= l.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (num / den).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (cos * cx1 - sin * cy1 + (a.0 + b.0) / 2.0, sin * cx1 + cos * cy1 + (a.1 + b.1) / 2.0);
    let ang = |ux: f32, uy: f32| uy.atan2(ux);
    let t1 = ang((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dt = ang((-x1 - cx1) / rx, (-y1 - cy1) / ry) - t1;
    if sweep && dt < 0.0 {
        dt += 2.0 * PI;
    } else if !sweep && dt > 0.0 {
        dt -= 2.0 * PI;
    }
    let n = (dt.abs() / FRAC_PI_2 - 1e-4).ceil().max(1.0) as usize;
    let step = dt / n as f32;
    let h = 4.0 / 3.0 * (step / 4.0).tan();
    // Точка й дотична на еліпсі для кута t.
    let pt = |t: f32| {
        let (st, ct) = t.sin_cos();
        let (px, py) = (rx * ct, ry * st);
        let (tx, ty) = (-rx * st, ry * ct);
        ((cos * px - sin * py + cx, sin * px + cos * py + cy), (cos * tx - sin * ty, sin * tx + cos * ty))
    };
    let mut t = t1;
    for i in 0..n {
        let (p0, d0) = pt(t);
        let (p1, d1) = pt(t + step);
        let end = if i + 1 == n { b } else { p1 };
        out.push(Cmd::Cubic(p0.0 + h * d0.0, p0.1 + h * d0.1, p1.0 - h * d1.0, p1.1 - h * d1.1, end.0, end.1));
        t += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_design_paths() {
        assert_eq!(parse("M5 3l12 7-12 7z"), vec![Cmd::Move(5.0, 3.0), Cmd::Line(17.0, 10.0), Cmd::Line(5.0, 17.0), Cmd::Close]);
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

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn arcs_become_quarter_cubics() {
        // Голова кота з макета: дві чверті кола r=7.
        let p = parse("M3 4l6 4h6l6-4v10a7 7 0 0 1-7 7h-4a7 7 0 0 1-7-7z");
        let cubics: Vec<_> = p
            .iter()
            .filter_map(|c| if let Cmd::Cubic(a, b, c, d, e, f) = c { Some([*a, *b, *c, *d, *e, *f]) } else { None })
            .collect();
        assert_eq!(cubics.len(), 2);
        // Як у вручну записаній кривій іконки трею: C21 17.866 17.866 21 14 21.
        let c = cubics[0];
        assert!(
            near(c[0], 21.0)
                && near(c[1], 17.866)
                && near(c[2], 17.866)
                && near(c[3], 21.0)
                && near(c[4], 14.0)
                && near(c[5], 21.0),
            "{c:?}"
        );
        // Повне коло двома півдугами (глобус) — 4 криві, кінець точно в початку.
        let g = parse("M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18");
        assert_eq!(g.iter().filter(|c| matches!(c, Cmd::Cubic(..))).count(), 4);
        assert_eq!(g.last(), Some(&Cmd::Cubic(g_last(&g).0, g_last(&g).1, g_last(&g).2, g_last(&g).3, 12.0, 3.0)));
        // Місяць (A з великою дугою) розбирається без паніки й закінчується в заданій точці.
        let m = parse("M20 14.5A8.500 8.500 0 1 1 10.500 4 7 7 0 0 0 20 14.5z");
        assert!(matches!(m[m.len() - 2], Cmd::Cubic(_, _, _, _, x, y) if near(x, 20.0) && near(y, 14.5)));
    }

    fn g_last(g: &[Cmd]) -> (f32, f32, f32, f32) {
        match g.last() {
            Some(Cmd::Cubic(a, b, c, d, _, _)) => (*a, *b, *c, *d),
            _ => (0.0, 0.0, 0.0, 0.0),
        }
    }
}
