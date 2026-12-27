//! PalLocalSaveData stores one square BGRA texture per map. Coordinates
//! are texture pixels measured from the top left, with exclusive upper bounds.
use anyhow::{Result, ensure};
use image::RgbaImage;

const MAX_EDITS: usize = 64;
/// At least four encoded bytes per point, including separators.
pub const MAX_POINTS: usize = 32768 / 4;

pub struct Mask {
    side: usize,
    pixels: Vec<u8>,
    state: &'static str,
    visible: usize,
}

enum Edit {
    Rect {
        rect: [usize; 4],
        alpha: u8,
    },
    Brush {
        path: Vec<[usize; 2]>,
        radius: usize,
        alpha: u8,
    },
}

fn draw(pixels: &mut [u8], n: usize, [x, y]: [usize; 2], radius: usize, alpha: u8) {
    for row in y.saturating_sub(radius)..=(y + radius).min(n - 1) {
        let dy = row.abs_diff(y);
        let dx = (radius * radius - dy * dy).isqrt();
        let first = row * n + x.saturating_sub(dx);
        let end = row * n + (x + dx + 1).min(n);
        for p in pixels[first * 4..end * 4].as_chunks_mut::<4>().0 {
            p[3] = alpha;
        }
    }
}

fn length([x, y]: [usize; 2], [a, b]: [usize; 2]) -> usize {
    x.abs_diff(a).max(y.abs_diff(b))
}

impl Mask {
    pub(in crate::save) fn read(side: usize, bytes: &[u8]) -> Result<Self> {
        ensure!(
            matches!(side, 1024 | 512) && bytes.len() == side * side * 4,
            "霧の画像サイズが一致しません"
        );
        let mut visible = 0;
        let mut hidden = 0;
        for pixel in bytes.as_chunks::<4>().0 {
            match pixel[3] {
                0 => visible += 1,
                255 => hidden += 1,
                _ => {}
            }
        }
        let state = if visible == side * side {
            "open"
        } else if hidden == side * side {
            "closed"
        } else {
            "partial"
        };
        Ok(Self {
            side,
            pixels: bytes.to_vec(),
            state,
            visible,
        })
    }
    pub fn side(&self) -> usize {
        self.side
    }
    pub fn state(&self) -> &'static str {
        self.state
    }
    pub fn percent(&self) -> f64 {
        100. * self.visible as f64 / (self.side * self.side) as f64
    }
    pub fn label(&self, value: &str) -> String {
        match value {
            "open" => "全面表示".into(),
            "closed" => "全面を霧で覆う".into(),
            "partial" => format!("一部表示　{:.1}%", self.percent()),
            _ => {
                let shown = value.matches("/0,").count();
                let hidden = value.matches("/255,").count();
                format!("晴らす {shown} 件　覆う {hidden} 件")
            }
        }
    }
    fn edits(&self, value: &str) -> Result<Vec<Edit>> {
        if value == self.state {
            return Ok(Vec::new());
        }
        if matches!(value, "open" | "closed") {
            return Ok(vec![Edit::Rect {
                rect: [0, 0, self.side, self.side],
                alpha: if value == "open" { 0 } else { 255 },
            }]);
        }
        ensure!(
            value.len() <= 32768 && value.starts_with("area/"),
            "霧の変更形式が不正です"
        );
        let mut result = Vec::new();
        let mut cost = 0;
        for (index, command) in value[5..].split('/').enumerate() {
            ensure!(
                index < MAX_EDITS,
                "霧の範囲は各地図で一度に {MAX_EDITS} 件までです"
            );
            if let Some((opacity, rest)) = command.split_once(",b,") {
                let alpha = opacity.parse::<u8>()?;
                let mut vals = rest.split(',').map(|s| {
                    let n = s.parse::<usize>()?;
                    ensure!(n.to_string() == s, "ブラシの値が不正です");
                    Ok(n)
                });
                let Some(Ok(radius)) = vals.next() else {
                    anyhow::bail!("ブラシの半径が不明です")
                };
                ensure!(
                    matches!(opacity, "0" | "255") && (1..=32).contains(&radius),
                    "ブラシの種類または半径が不正です"
                );
                let mut path = vec![];
                while let Some(x) = vals.next() {
                    let Some(y) = vals.next() else {
                        anyhow::bail!("ブラシの座標が不足しています")
                    };
                    let point = [x?, y?];
                    ensure!(
                        point.iter().all(|&v| v < self.side) && path.len() < MAX_POINTS,
                        "ブラシの座標または点数が範囲外です"
                    );
                    cost += path.last().map_or(1, |prev| length(*prev, point));
                    ensure!(cost <= 32768, "描画が長すぎます。一度反映してください");
                    path.push(point);
                }
                ensure!(!path.is_empty(), "ブラシの座標が空です");
                // Keep a long drag as a single undo command. The final
                // point of each piece begins the next to preserve the line.
                let mut start = 0;
                loop {
                    let end = (start + 1024).min(path.len());
                    result.push(Edit::Brush {
                        path: path[start..end].to_vec(),
                        radius,
                        alpha,
                    });
                    if end == path.len() {
                        break;
                    }
                    start = end - 1;
                }
                continue;
            }
            let mut parts = command.split(',');
            let mut numbers = [0usize; 5];
            for n in &mut numbers {
                let raw = parts.next().unwrap_or_default();
                *n = raw.parse()?;
                ensure!(raw == n.to_string(), "範囲に不正な数値があります");
            }
            let [alpha, x, y, right, bottom] = numbers;
            ensure!(
                parts.next().is_none()
                    && matches!(alpha, 0 | 255)
                    && x < right
                    && right <= self.side
                    && y < bottom
                    && bottom <= self.side,
                "霧の変更範囲が地図の外です"
            );
            ensure!(
                [x, y, right, bottom] != [0, 0, self.side, self.side],
                "全域の変更には全域ボタンを使用してください"
            );
            result.push(Edit::Rect {
                rect: [x, y, right, bottom],
                alpha: alpha as u8,
            });
        }
        Ok(result)
    }
    pub(in crate::save) fn check(&self, value: &str) -> Result<()> {
        self.edits(value).map(|_| ())
    }
    pub fn append(&self, current: &str, rect: [usize; 4], reveal: bool) -> Result<String> {
        ensure!(
            current == self.state || current.starts_with("area/"),
            "先に全域の変更を戻してください"
        );
        let base = if current == self.state {
            "area"
        } else {
            current
        };
        let [x, y, right, bottom] = rect;
        let alpha = if reveal { 0 } else { 255 };
        let next = format!("{base}/{alpha},{x},{y},{right},{bottom}");
        self.check(&next)?;
        Ok(next)
    }
    /// Store one drag as one undo step without exposing raw texture bytes.
    pub fn stroke(
        &self,
        current: &str,
        path: &[[usize; 2]],
        radius: usize,
        reveal: bool,
    ) -> Result<String> {
        use std::fmt::Write;
        ensure!(
            current == self.state || current.starts_with("area/"),
            "先に全域の変更を戻してください"
        );
        ensure!(
            (1..=MAX_POINTS).contains(&path.len()) && current.len() <= 32768,
            "描画が長すぎます。一度反映してください"
        );
        let base = if current == self.state {
            "area"
        } else {
            current
        };
        let alpha = if reveal { 0 } else { 255 };
        let mut next = format!("{base}/{alpha},b,{radius}");
        for [x, y] in path {
            write!(&mut next, ",{x},{y}")?;
        }
        ensure!(
            next.len() <= 32768,
            "描画が長すぎます。一度反映してください"
        );
        self.check(&next)?;
        Ok(next)
    }
    pub fn undo<'a>(&self, current: &'a str) -> Option<&'a str> {
        current.strip_prefix("area/")?;
        let (prefix, _) = current.rsplit_once('/')?;
        Some(if prefix == "area" { self.state } else { prefix })
    }
    pub(in crate::save) fn render(&self, value: &str) -> Result<Vec<u8>> {
        let edits = self.edits(value)?;
        let mut bytes = self.pixels.clone();
        for op in edits {
            match op {
                Edit::Brush {
                    radius,
                    path,
                    alpha,
                } => {
                    draw(&mut bytes, self.side, path[0], radius, alpha);
                    for pair in path.windows(2) {
                        let [a, b] = [pair[0], pair[1]];
                        let n = length(a, b);
                        for k in 1..=n {
                            let pos =
                                std::array::from_fn(|j| (a[j] * (n - k) + b[j] * k + n / 2) / n);
                            draw(&mut bytes, self.side, pos, radius, alpha);
                        }
                    }
                }
                Edit::Rect {
                    rect: [x, y, right, bottom],
                    alpha,
                } => {
                    for row in y..bottom {
                        let start = (row * self.side + x) * 4;
                        let end = (row * self.side + right) * 4;
                        for pixel in bytes[start..end].as_chunks_mut::<4>().0 {
                            pixel[3] = alpha;
                        }
                    }
                }
            }
        }
        Ok(bytes)
    }
    pub(in crate::save) fn verify(&self, value: &str, after: &Mask) -> Result<()> {
        ensure!(
            self.render(value)? == after.pixels,
            "霧の変更後の画素が一致しません"
        );
        Ok(())
    }
    pub fn preview(&self, value: &str) -> Result<RgbaImage> {
        let mut pixels = self.render(value)?;
        for p in pixels.as_chunks_mut::<4>().0 {
            *p = [0, 0, 0, (u16::from(p[3]) * 3 / 4) as u8];
        }
        let size = self.side as u32;
        Ok(RgbaImage::from_raw(size, size, pixels).unwrap())
    }
}

#[test]
fn long_strokes_reach_the_end_and_undo_together() {
    let mask = Mask::read(512, &vec![255; 512 * 512 * 4]).unwrap();
    let path = (0..1500)
        .map(|i| {
            [
                if (i / 500) % 2 == 0 {
                    i % 500
                } else {
                    499 - i % 500
                },
                i / 500 * 4,
            ]
        })
        .collect::<Vec<_>>();
    let next = mask.stroke(mask.state(), &path, 1, true).unwrap();
    let bytes = mask.render(&next).unwrap();
    assert_eq!(bytes[(512 * 8 + 499) * 4 + 3], 0);
    assert_eq!(mask.undo(&next), Some(mask.state()));
    assert_eq!(bytes[512 * 11 * 4 + 3], 255);
    assert!(
        mask.stroke(mask.state(), &vec![[0, 0]; MAX_POINTS + 1], 1, true)
            .is_err()
    );
}
