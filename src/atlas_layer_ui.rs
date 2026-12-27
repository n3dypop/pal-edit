//! The world map's layers: fast travel points, bosses, merchants, chests
//! and the rest the game places, each shown or hidden by its chip.
use super::*;
use pal_edit::save::atlas::LAYERS;

impl Console {
    /// The name shown for a place: a boss by the record it clears.
    fn place_name(&self, layer: usize, name: &str) -> String {
        let kind = LAYERS[layer].1;
        if LAYERS[layer].0 == "alpha" {
            return match self.view.flag_keys.get(
                &format!("exploration/record/NormalBossDefeatFlag/{name}").to_ascii_lowercase(),
            ) {
                Some(&i) => format!("{kind}　{}", self.fields[i].name),
                None => kind.to_owned(),
            };
        }
        if name.is_empty() || name == kind {
            kind.to_owned()
        } else {
            format!("{kind}　{name}")
        }
    }
}

impl Editor {
    /// How many places of each layer the sheet holds.
    fn layer_counts(c: &Console, tree: bool) -> Vec<usize> {
        let mut counts = vec![0usize; LAYERS.len()];
        for p in &c.view.art.data.places {
            if c.view
                .art
                .maps
                .iter()
                .any(|(b, _)| b.tree == tree && b.project(p.at).is_some())
            {
                counts[p.layer] += 1;
            }
        }
        counts
    }

    /// The lines the layer chips wrap to in `width`, so the map below
    /// leaves them room: each chip is its padding, picture, name and count.
    pub(super) fn layer_rows(c: &Console, tree: bool, width: f32) -> usize {
        let counts = Self::layer_counts(c, tree);
        let (mut rows, mut line) = (1, 0.);
        for (n, &(key, name, _)) in LAYERS.iter().enumerate() {
            if counts[n] == 0 || key == "skycloud" {
                continue;
            }
            let w = 16.
                + 16.
                + 8.
                + name.chars().count() as f32 * 10.5
                + counts[n].to_string().len() as f32 * 7.
                + 2.;
            if line > 0. && line + 4. + w > width {
                rows += 1;
                line = w;
            } else {
                line += if line > 0. { 4. + w } else { w };
            }
        }
        rows
    }

    /// Chips that show or hide each layer, with how many places it has.
    pub(super) fn layer_chips(&self, c: &Console, tree: bool, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let counts = Self::layer_counts(c, tree);
        let mut chips = row().flex_none().flex_wrap().gap_1();
        for (n, &(key, name, color)) in LAYERS.iter().enumerate() {
            // The clouds follow the save's own "show the clouds" flag.
            if counts[n] == 0 || key == "skycloud" {
                continue;
            }
            let on = c.view.layers.contains(&n);
            let face = c.view.art.icons.get(&format!("layer:{key}")).cloned();
            chips = chips.child(
                act(("map-layer", n), cx, move |e, _| {
                    if let Panel::Settings(c) = &mut e.panel
                        && !c.view.layers.remove(&n)
                    {
                        c.view.layers.insert(n);
                    }
                })
                .aria_label(tr(format!(
                    "{name}　{} 件　{}",
                    counts[n],
                    if on { "表示中" } else { "非表示" }
                )))
                .aria_selected(on)
                .gap_1()
                .px_2()
                .h(px(26.))
                .rounded(px(13.))
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .bg(rgb(if on { t.soft } else { t.base }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .map(|d| match face {
                    Some(face) => d.child(
                        div()
                            .size(px(16.))
                            .rounded_full()
                            .bg(rgb(0x142330))
                            .child(img(face).size(px(16.)).flex_none()),
                    ),
                    None => d.child(dot(color)),
                })
                .child(txt(name, 12., if on { t.fg } else { t.dim }))
                .child(mono(counts[n].to_string(), 11., t.dim)),
            );
        }
        chips
    }

    /// The shown layers' places on the map as small marks named on hover.
    pub(super) fn layer_marks(
        &self,
        c: &Console,
        mut map: Stateful<Div>,
        bounds: MapBounds,
        cam: Camera,
        side: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        // The sky islands' clouds: a picture over the map, not a mark,
        // shown as the game shows it, while the save's flag is on.
        let clouds = c
            .fields
            .iter()
            .position(|f| f.key.ends_with("/Local_ShowSkyIslandCloudOnWorldMapUI"))
            .is_some_and(|i| c.value(i) == "1");
        if clouds
            && !bounds.tree
            && let Some(pic) = c.view.art.icons.get("skycloud")
        {
            for p in &c.view.art.data.places {
                if LAYERS[p.layer].0 != "skycloud" {
                    continue;
                }
                let Some(uv) = bounds.project(p.at) else {
                    continue;
                };
                let [u, v] = cam.place(uv);
                let (x, y) = (u as f32 * side, v as f32 * side);
                let d = side * cam.zoom as f32 * 400. / 2048.;
                map = map.child(
                    img(pic.clone())
                        .absolute()
                        .left(px(x - d / 2.))
                        .top(px(y - d / 2.))
                        .size(px(d)),
                );
            }
        }
        if c.view.layers.is_empty() {
            return map;
        }
        let mut groups = BTreeMap::new();
        let clear = c.view.art.icons.get("layer:clear").cloned();
        for (n, p) in c.view.art.data.places.iter().enumerate() {
            if !c.view.layers.contains(&p.layer) || LAYERS[p.layer].0 == "skycloud" {
                continue;
            }
            let Some(uv) = bounds.project(p.at) else {
                continue;
            };
            let [u, v] = cam.place(uv);
            if !cam.inside([u, v]) {
                continue;
            }
            let (x, y) = (u as f32 * side, v as f32 * side);
            let cell = if cam.zoom <= 2. {
                ((x / 20.) as usize, (y / 20.) as usize)
            } else {
                (n, 0)
            };
            let group = groups
                .entry((p.layer, cell))
                .or_insert((n, p, x, y, 0usize));
            group.4 += 1;
        }
        for (n, p, x, y, count) in groups.into_values() {
            let (key, _, color) = LAYERS[p.layer];
            let face = p
                .icon
                .as_ref()
                .and_then(|i| c.view.art.icons.get(i))
                .or_else(|| c.view.art.icons.get(&format!("layer:{key}")))
                .cloned();
            let d = if face.is_some() { 20. } else { 10. };
            // Taken or reached by this player: faint, and said so.
            let state = flag_state(p.flags.iter().filter_map(|k| {
                c.view
                    .flag_keys
                    .get(&k.to_ascii_lowercase())
                    .map(|&i| c.value(i))
            }));
            let state = state.filter(|_| count == 1);
            let label = match state {
                Some(true) => format!("{}　取得済み", c.place_name(p.layer, &p.name)),
                Some(false) => format!("{}　未取得", c.place_name(p.layer, &p.name)),
                None if !p.flags.is_empty() => format!("{}　不明", c.place_name(p.layer, &p.name)),
                None => c.place_name(p.layer, &p.name),
            };
            map = map.child(
                // Reachable by Tab, so a keyboard reaches each mark's name.
                div()
                    .id(("place", n))
                    .press(("place", n), cx)
                    .role(Role::Image)
                    .hint(
                        t,
                        if count > 1 {
                            format!("{}　{count} 件　拡大して確認", LAYERS[p.layer].1)
                        } else {
                            label
                        },
                    )
                    .when(state == Some(true), |d| d.opacity(0.4))
                    .absolute()
                    .left(px(x - d / 2.))
                    .top(px(y - d / 2.))
                    .size(px(d))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|el| match face {
                        Some(face) => el
                            .bg(gpui::rgba(0x0e1a24c8))
                            .border_1()
                            .border_color(rgb(color))
                            .child(img(face).size(px(d - 4.))),
                        None => el.bg(rgb(color)).border_1().border_color(rgb(0x142330)),
                    })
                    .when(count > 1, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(-7.))
                                .right(px(-8.))
                                .rounded_full()
                                .bg(rgb(t.fg))
                                .px_1()
                                .child(mono(count.to_string(), 10., t.surface)),
                        )
                    })
                    // Taken: the game's clear check on the mark's corner.
                    .when_some(
                        clear.clone().filter(|_| state == Some(true)),
                        |el, check| {
                            el.child(
                                img(check)
                                    .absolute()
                                    .right(px(-5.))
                                    .bottom(px(-5.))
                                    .size(px(12.)),
                            )
                        },
                    ),
            );
        }
        map
    }
}

fn flag_state<'a>(values: impl Iterator<Item = &'a str>) -> Option<bool> {
    let mut result = None;
    for value in values {
        match value {
            "1" => return Some(true),
            "0" => result = Some(false),
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod flag_tests {
    use super::flag_state;
    #[test]
    fn missing_is_distinct_from_false_and_any_true_wins() {
        assert_eq!(flag_state([].into_iter()), None);
        assert_eq!(flag_state(["0"].into_iter()), Some(false));
        assert_eq!(flag_state(["0", "1"].into_iter()), Some(true));
    }
}
