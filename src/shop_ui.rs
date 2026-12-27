//! A read-only catalogue for the actual NPC instances in this save.
use super::*;
use pal_edit::assets::shops::{Kind, Stock};
use std::collections::{BTreeSet, HashMap};

struct Seller {
    pal: usize,
    stock: Stock,
}

pub(crate) struct ShopPage {
    sellers: Vec<Seller>,
    active: usize,
    pictures: HashMap<String, Arc<RenderImage>>,
}

impl Editor {
    pub(super) fn open_shops(&mut self, selected: Option<usize>, cx: &mut Context<Self>) {
        let (Some(s), Some(g)) = (&self.data, self.game.clone()) else {
            return;
        };
        let mut sellers = vec![];
        for (pal, p) in s
            .world
            .pals
            .iter()
            .enumerate()
            .filter(|(_, p)| s.visible(p))
        {
            match g.assets.shop(&p.id, p.npc.as_deref()) {
                Ok(Some(stock)) => sellers.push(Seller {
                    pal,
                    stock: stock.clone(),
                }),
                Ok(None) => {}
                Err(e) => {
                    self.warn(format!("本体の販売データを照合できません　{e:#}"));
                    return;
                }
            }
        }
        if sellers.is_empty() {
            self.warn("このプレイヤーの保管先に販売データを照合できる商人がいません".into());
            return;
        }
        let focus = selected.unwrap_or(s.selected);
        let active = sellers.iter().position(|v| v.pal == focus).unwrap_or(0);
        self.run(cx,"商人の販売データと画像を照合しています…",move||{
            let mut items=BTreeSet::new();
            let mut pals=BTreeSet::new();
            for seller in &sellers {
                let target=if matches!(seller.stock.kind,Kind::Pals{..}){&mut pals}else{&mut items};
                target.extend(seller.stock.products.iter().map(|p|p.id.as_str()));
            }
            let mut pictures=item_pictures(&g,items.into_iter());
            for id in pals{
                if let Ok(p)=g.assets.portrait(id,None) {pictures.insert(id.to_string(),image_source(p));}
            }
            Ok(ShopPage{sellers,active,pictures})
        },|e,page|{
            e.filter.clear();e.panel=Panel::Shops(Box::new(page));
            e.notice="本体の販売候補を表示しています。入荷状況や購入済みの数はゲーム内で確認してください".into();
        });
    }
    pub(super) fn shop_body(
        &self,
        page: &ShopPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let s = self.data.as_ref().unwrap();
        let mut list = col()
            .id("shop-list")
            .flex_1()
            .min_h_0()
            .scroll_y("shop-list")
            .gap_1();
        let query = roster_ui::fold(self.filter.text.trim());
        let hit = |name: &str, id: &str| {
            query.is_empty()
                || roster_ui::fold(name).contains(&query)
                || roster_ui::fold(id).contains(&query)
        };
        let hits = page
            .sellers
            .iter()
            .enumerate()
            .filter(|(_, seller)| {
                seller.stock.products.iter().any(|p| hit(&p.name, &p.id)) || query.is_empty()
            })
            .collect::<Vec<_>>();
        let active_seller = hits
            .iter()
            .find(|(i, _)| *i == page.active)
            .or_else(|| hits.first())
            .copied();
        for &(index, seller) in &hits {
            let i = seller.pal;
            let p = &s.world.pals[i];
            let active = Some(index) == active_seller.map(|(i, _)| i);
            list = list.child(
                act(("seller", index), cx, move |e, _| {
                    if let Panel::Shops(page) = &mut e.panel {
                        page.active = index;
                    }
                })
                .aria_label(tr(format!(
                    "{}　{} / {}",
                    s.labels[i],
                    place(p.location),
                    s.world.slot_text(p)
                )))
                .aria_selected(active)
                .gap_2()
                .flex_none()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(if active { t.fg } else { t.surface }))
                .bg(rgb(if active { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(self.icon(s, i, 39.))
                .child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .gap_1()
                        .child(bold(s.labels[i].clone(), 13., t.fg).truncate())
                        .child(
                            txt(
                                format!("{}　/　{}", place(p.location), s.world.slot_text(p)),
                                12.,
                                t.dim,
                            )
                            .truncate(),
                        ),
                )
                .child(symbol(NEXT, 14., t.dim)),
            );
        }
        let left = col()
            .w(px(257.))
            .flex_none()
            .bg(rgb(t.surface))
            .p_3()
            .gap_3()
            .border_r_1()
            .border_color(rgb(t.line))
            .child(
                row()
                    .gap_2()
                    .child(bold("商人", 16., t.fg))
                    .child(t.badge(format!("{} 体", hits.len()), t.dim)),
            )
            .child(self.filter.view(window, t, false, "名前・ID で検索", cx))
            .child(list);
        let Some((_, seller)) = active_seller else {
            return row()
                .flex_1()
                .child(left.h_full())
                .child(note("該当する個体がありません", t.dim));
        };
        let i = seller.pal;
        let p = &s.world.pals[i];
        let stock = &seller.stock;
        let (label, unit) = match &stock.kind {
            Kind::Pals {
                min_level,
                max_level,
            } => (
                "販売パルの候補",
                format!("抽選　Lv.{min_level}〜{max_level}"),
            ),
            Kind::Items { currency } => (
                "取扱アイテム",
                format!("通貨　{}", currency.as_deref().unwrap_or("金貨")),
            ),
        };
        let header = row()
            .gap_3()
            .flex_none()
            .child(self.icon(s, i, 62.))
            .child(
                col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(bold(s.labels[i].clone(), 20., t.fg).truncate())
                    .child(
                        txt(
                            format!(
                                "{}　/　{}　　{}　·　{}",
                                place(p.location),
                                s.world.slot_text(p),
                                p.id,
                                stock.table
                            ),
                            12.,
                            t.dim,
                        )
                        .truncate(),
                    ),
            )
            .child(t.tool(
                "show-shop-pal",
                Icon::Eye,
                "個体を開く",
                t.fg,
                cx,
                move |e, _| {
                    e.panel = Panel::Roster;
                    e.reveal(i);
                    e.notice = "商人の個体を選択しました".into();
                },
            ));
        let mut cards = col()
            .id(("shop-grid", i))
            .role(Role::List)
            .aria_label(tr(label))
            .flex_1()
            .min_h_0()
            .scroll_y(("shop-grid", i))
            .gap_2()
            .pb_4();
        let columns = if f32::from(window.viewport_size().width) < 1140. {
            2
        } else {
            3
        };
        let products = stock
            .products
            .iter()
            .filter(|p| hit(&p.name, &p.id))
            .collect::<Vec<_>>();
        for chunk in products.chunks(columns) {
            let mut line = row().flex_none().gap_2();
            for item in chunk {
                let pal = matches!(stock.kind, Kind::Pals { .. });
                let mut art = row().size(px(47.)).flex_none().justify_center();
                if !pal && let Some(mark) = self.rarity_mark(&item.id, 8.) {
                    art = art.relative().child(mark);
                }
                if pal {
                    art = art
                        .rounded_full()
                        .bg(rgb(t.avatar))
                        .border_1()
                        .border_color(rgb(t.ring));
                }
                if let Some(picture) = page.pictures.get(&item.id) {
                    art = art.child(
                        img(self.fitted(picture, 45.))
                            .object_fit(ObjectFit::Contain)
                            .size(px(45.))
                            .when(pal, |p| p.rounded_full()),
                    );
                } else {
                    art = art.child(if let Some(pic) = self.unknown_pic(30.) {
                        pic.into_any_element()
                    } else {
                        txt("?", 16., t.dim).into_any_element()
                    });
                }
                // The amount sits on the picture, as in the game guide.
                let art = div()
                    .relative()
                    .flex_none()
                    .child(art)
                    .when(item.amount > 1, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(-3.))
                                .right(px(-6.))
                                .px(px(5.))
                                .rounded(px(8.))
                                .bg(rgb(t.fg))
                                .border_1()
                                .border_color(rgb(t.surface))
                                .child(mono(format!("{}", item.amount), 11., t.surface)),
                        )
                    });
                let name = item.name.clone();
                let subtitle = match (&stock.kind, item.cost) {
                    (
                        Kind::Items {
                            currency: Some(currency),
                        },
                        Some(cost),
                    ) => format!("{cost} {currency}"),
                    (Kind::Items { currency: None }, Some(cost)) => format!("{cost} 金貨"),
                    (
                        Kind::Pals {
                            min_level,
                            max_level,
                        },
                        _,
                    ) => format!("Lv.{min_level}〜{max_level}"),
                    _ => "価格不明".into(),
                };
                let speech = if item.amount > 1 {
                    format!("{} {} 個　{subtitle}", item.name, item.amount)
                } else {
                    format!("{}　{subtitle}", item.name)
                };
                line = line.child(
                    row()
                        .id(SharedString::from(format!("shop-item-{}", item.id)))
                        .role(Role::ListItem)
                        .aria_label(tr(speech))
                        .min_w_0()
                        .flex_1()
                        .gap_2()
                        .px_3()
                        .py_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(t.line))
                        .bg(rgb(t.surface))
                        .child(art)
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(note(name, t.fg).text_size(font_px(13.)))
                                .child(txt(subtitle, 11., t.dim).truncate()),
                        ),
                );
            }
            for _ in chunk.len()..columns {
                line = line.child(div().flex_1().px_3().border_1().border_color(rgb(t.base)));
            }
            cards = cards.child(line);
        }
        row()
            .flex_1()
            .min_h_0()
            .items_start()
            .child(left.h_full())
            .child(
                col()
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .p_5()
                    .gap_4()
                    .child(header)
                    .child(t.line())
                    .child(
                        row()
                            .gap_2()
                            .flex_none()
                            .child(bold(label, 16., t.fg))
                            .child(t.badge(format!("{} 件", products.len()), t.dim))
                            .child(gap())
                            .child(txt(unit, 13., t.dim)),
                    )
                    .child(cards),
            )
    }
}
