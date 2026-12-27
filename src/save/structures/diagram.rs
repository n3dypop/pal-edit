//! Standalone vector plan. No map textures, GUIDs, sign text, paths or
//! absolute world coordinates. Labels come only from the structure catalog.
use super::*;
use std::{fmt::Write, io::Write as _, path::Path};

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// Same orientation as the map. The center of the camp is the local origin.
fn xy(f: &Floor, pos: [f64; 3]) -> [f64; 2] {
    let k = 408. / f.radius;
    [
        500. + (pos[1] - f.center[1]) * k,
        500. - (pos[0] - f.center[0]) * k,
    ]
}

fn rect(svg: &mut String, f: &Floor, pos: [f64; 3], yaw: f64, half: [f64; 2]) -> Result<()> {
    let [x, y] = xy(f, pos);
    let [width, height] = [half[1], half[0]].map(|a| 816. * a / f.radius);
    writeln!(
        svg,
        r#"<rect width="{width:.3}" height="{height:.3}" transform="translate({x:.3} {y:.3}) rotate({:.3}) translate({:.3} {:.3})"/>"#,
        yaw.to_degrees(),
        -width / 2.,
        -height / 2.
    )?;
    Ok(())
}

impl FloorPlan {
    /// Export the selected equipment's original layer. Overhead obstructions
    /// depend on the clearance height of the equipment chosen as the anchor.
    pub fn export_diagram(
        &self,
        path: &Path,
        anchor: usize,
        selected: &BTreeSet<usize>,
    ) -> Result<()> {
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("svg")),
            ".svg ファイルを指定してください"
        );
        let target = self
            .selections
            .get(&anchor)
            .context("基準の設備を選択してください")?;
        let f = self
            .floor(anchor, cm(target.source.xyz[2]))
            .context("接地している階がありません")?;
        let layer = self.layer(anchor);
        let visible = layer.iter().map(|o| o.no).collect::<BTreeSet<_>>();
        ensure!(
            selected.contains(&anchor) && selected.is_subset(&visible),
            "同じ階の設備を選択してください"
        );
        let mut svg = String::from(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1240 1000" width="1240" height="1000">
<title>Pal Edit · 設備配置図</title>
<rect width="1240" height="1000" fill="#fff"/>
<g font-family="Yu Gothic UI, sans-serif" fill="#171717">
<text x="50" y="52" font-size="24" font-weight="bold">Pal Edit　設備配置図</text>
<text x="950" y="52" font-size="14" fill="#595959">読み込み時の配置　·　拠点中心を基準に表示</text>
<path d="M950 84V914" stroke="#e5e5e5"/>
<defs><clipPath id="map"><rect x="12" y="84" width="929" height="840"/></clipPath></defs>
<g clip-path="url(#map)">
<g stroke="#b5b5b5" stroke-dasharray="4 8"><path d="M500 92V908 M92 500H908"/></g>
<g fill="#e8f7f4" stroke="#39786d" stroke-width="1.25">
"##,
        );
        for t in &f.tiles {
            rect(&mut svg, &f, t.xyz, t.yaw, [HALF_TILE; 2])?;
        }
        svg.push_str(
            r##"</g><g fill="#f58c77" fill-opacity=".22" stroke="#c57666" stroke-opacity=".6">"##,
        );
        for ob in &f.objects {
            if visible.contains(&ob.no) {
                continue;
            }
            if let Some(half) = ob.half_extents {
                rect(&mut svg, &f, ob.xyz, ob.yaw, half)?;
            } else {
                let [x, y] = xy(&f, ob.xyz);
                writeln!(
                    svg,
                    r#"<circle cx="{x:.3}" cy="{y:.3}" r="{:.3}"/>"#,
                    ob.radius * 408. / f.radius
                )?;
            }
        }
        svg.push_str(r##"</g><circle cx="500" cy="500" r="408" fill="none" stroke="#888" stroke-dasharray="8 5"/>
</g><text x="500" y="81" font-size="15" text-anchor="middle">N ↑</text>"##);
        for obj in layer.iter().filter(|o| selected.contains(&o.no)) {
            let [x, y] = xy(&f, obj.xyz);
            writeln!(
                svg,
                r##"<circle cx="{x:.3}" cy="{y:.3}" r="{:.3}" fill="#1970e5" fill-opacity=".12" stroke="#1970e5"/>"##,
                obj.radius * 408. / f.radius
            )?;
        }
        for obj in &layer {
            let [x, y] = xy(&f, obj.xyz);
            let ink = if selected.contains(&obj.no) {
                "#0065d5"
            } else {
                "#076b60"
            };
            let name = escape(&self.selections[&obj.no].label);
            let (s, c) = obj.yaw.sin_cos();
            writeln!(
                svg,
                r##"<g transform="translate({x:.3} {y:.3})"><title>{name}　X {:+.2} Y {:+.2} cm</title>
<path d="M0 0l{:.3} {:.3}" stroke="{ink}" stroke-width="2"/>
<circle r="4" fill="{ink}" stroke="#fff"/></g>"##,
                obj.xyz[0] - f.center[0],
                obj.xyz[1] - f.center[1],
                11. * s,
                -11. * c
            )?;
        }
        for (i, no) in selected.iter().take(16).enumerate() {
            let [x, y] = xy(&f, self.selections[no].source.xyz);
            let label = escape(&self.selections[no].label);
            writeln!(
                svg,
                r##"<text x="{:.3}" y="{:.3}" font-size="12" font-weight="bold" fill="#034c9d" stroke="white" stroke-width="3" paint-order="stroke">#{no}</text>
<text x="976" y="{}" font-size="13">{label}</text>"##,
                x + 6.,
                y - 6.,
                358 + i * 26
            )?;
        }
        if selected.len() > 16 {
            writeln!(
                svg,
                r#"<text x="976" y="790" font-size="13">ほか {} 台</text>"#,
                selected.len() - 16
            )?;
        }
        for (n, (color, label)) in [
            ("#39786d", "支持床　400 cm 角"),
            ("#c57666", "障害物の概算範囲"),
            ("#076b60", "移設候補と向き"),
            ("#0065d5", "選択中の設備と余白"),
        ]
        .into_iter()
        .enumerate()
        {
            writeln!(
                svg,
                r#"<g transform="translate(980 {})"><circle r="5" fill="{color}"/><text x="16" y="5" font-size="14">{label}</text></g>"#,
                128 + n * 34
            )?;
        }
        writeln!(
            svg,
            r##"<text x="976" y="318" font-size="18" font-weight="bold">選択 {} / {} 台</text>
<text x="976" y="855" font-size="14">支持床 {} 枚</text>
<text x="976" y="885" font-size="14">拠点半径 {:.0} cm</text>
<text x="50" y="958" font-size="14" fill="#555">設備 #{anchor} の接地階　·　障害物と余白は編集時の目安です。地形、通路、物理判定は含みません。</text></g></svg>"##,
            selected.len(),
            visible.len(),
            f.tiles.len(),
            f.radius
        )?;
        let mut tmp =
            tempfile::NamedTempFile::new_in(path.parent().context("保存先を選択してください")?)?;
        tmp.write_all(svg.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)
            .map_err(|e| e.error)
            .context("階層図を書き込めません")?;
        Ok(())
    }
}
