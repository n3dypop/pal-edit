//! Add or dismantle a completed, floor-supported object. Preserve every
//! structural socket. Only empty, unlinked storage may follow a chest.
use super::*;

impl Target {
    pub(in crate::save::structures::placement) fn template(
        d: &[u8],
        f: &Fields,
        place: &Place,
        kind: &str,
    ) -> Result<(usize, Fields)> {
        let model_tag = f.get("Model", "StructProperty:PalMapObjectModelSaveData")?;
        let model = model_tag.fields(d)?;
        let m = model.get("RawData", RAW)?.body.start + 4;
        let own = f.get(
            "ConcreteModel",
            "StructProperty:PalMapObjectConcreteModelSaveData",
        )?;
        let own_fields = own.fields(d)?;
        let raw = own_fields.get("RawData", RAW)?;
        let c = raw.body.start + 4;
        ensure!(
            raw.body.len() >= 40 && model.get("RawData", RAW)?.body.len() == 265,
            "設備データの長さが異なります"
        );
        let build = model
            .get(
                "BuildProcess",
                "StructProperty:PalMapObjectBuildProcessSaveData",
            )?
            .fields(d)?;
        let paint = model
            .get("Paint", "StructProperty:PalMapObjectPaintSaveData")?
            .fields(d)?;
        let connector = model.get("Connector", CONNECTOR)?.fields(d)?;
        // Metal chests have a serialized default material, even when unpainted.
        let paint_ok = if place.store.is_some() {
            model_tag.body.len() == 1365
                && paint.get("CustomVersionData", RAW)?.body.len() == 28
                && paint.get("RawData", RAW)?.body.len() == 28
                && paint.raw(d)?.take(24)?
                    == [1.0f32, 1., 1., 1., 0., 0.]
                        .map(f32::to_le_bytes)
                        .as_flattened()
        } else {
            model_tag.body.len() == 1317
                && paint.get("CustomVersionData", RAW)?.body.len() == 4
                && paint.get("RawData", RAW)?.value::<4>(d)? == [0; 4]
        };
        // Require the same known empty defaults as a completed piece.
        // Opaque module payloads, custom versions of the layout or damaged
        // templates must not be propagated to a new model.
        ensure!(
            f.map.len() == 3
                && model.map.len() == 6
                && paint_ok
                && model.get("CustomVersionData", RAW)?.body.len() == 48
                && own_fields.map.len() == 3
                && [&build, &paint, &connector]
                    .iter()
                    .all(|f| f.map.len() == 2)
                && [&build, &own_fields, &connector].iter().all(|f| f
                    .get("CustomVersionData", RAW)
                    .is_ok_and(|t| t.body.len() == 28))
                && build.raw(d)?.take(21)?[1..] == [0; 20]
                && connector.raw(d)?.offset() == place.link
                && model
                    .get("EffectMap", "MapProperty:EnumProperty:StructProperty")?
                    .value::<8>(d)?
                    == [0; 8]
                && m + 72 == place.transform
                && d[m..m + 16] == place.id
                && d[c..c + 16] == place.concrete
                && d[m + 216] == 1
                && d[m + 217..m + 237] == [0; 20]
                && d[m + 253..m + 261] == [0; 8]
                && integer(d, m + 64) == integer(d, m + 68)
                && integer(d, m + 64) > 0
                && f.get("MapObjectId", "NameProperty")?.text(d)? == kind,
            "見本の完成・耐久・付属データを確認できません"
        );
        Ok((m, own_fields))
    }

    fn editable_piece(&self) -> bool {
        self.template_ok
            && self.place.job.is_none()
            && match self.place.store {
                Some(_) => self.place.chest.is_some(),
                None => standalone(&self.kind) || self.kind == "Signboard",
            }
    }

    fn build_block(&self) -> Option<&'static str> {
        let Some(rules) = self.area.rules.as_ref() else {
            return Some("建築数の上限を確認できません");
        };
        let kind = self.kind.to_ascii_lowercase();
        let Some(&limit) = rules.limits.get(&kind) else {
            return Some("本体の同種設備の設置上限を確認できません");
        };
        let total = self
            .area
            .per_camp
            .get(&self.base)
            .copied()
            .unwrap_or_default();
        let count = self
            .area
            .per_kind
            .get(&(self.base, kind))
            .copied()
            .unwrap_or_default();
        build_block(rules.max, total, limit, count)
    }

    pub(in crate::save::structures) fn build_setting(&self) -> Option<Setting> {
        if !self.editable_piece() {
            return None;
        }
        if let Some(reason) = self.build_block() {
            return Some(Setting {
                category: None,
                section: "設備の新設".into(),
                key: format!("build/{}", self.no),
                name: self.label.clone(),
                detail: reason.into(),
                value: "上限を確認".into(),
                control: Control::ReadOnly,
            });
        }
        let extra = if self.place.store.is_some() {
            "空のチェストに分類設定を引き継ぎます。"
        } else if self.kind == "Signboard" {
            "看板は空欄になります。"
        } else {
            ""
        };
        Some(Setting {
            category: None,
            section: "設備の新設".into(),
            key: format!("build/{}", self.no),
            name: format!("{} を見本に新設", self.label),
            detail: format!(
                "地図で Shift＋クリック後に＋、または X,Y,接地Z を整数cmで入力。向きは見本を維持。{extra}素材消費なし。"
            ),
            value: String::new(),
            control: Control::Text(48),
        })
    }

    pub(in crate::save::structures) fn remove_setting(&self) -> Option<Setting> {
        if !self.editable_piece() {
            return None;
        }
        let [x, y, z] = self.area.blocks[&self.place.id].pose.xyz;
        let note = if self.place.store.is_some() {
            "空の収納と分類設定も削除。"
        } else if self.kind == "Signboard" {
            "看板の本文も削除。"
        } else {
            ""
        };
        // Row numbers can change after a removal. Bind the request to the
        // exact model to prevent a stale action deleting its successor.
        let value = format!("{:032x}", u128::from_le_bytes(self.place.id));
        Some(Setting {
            category: None,
            section: "設備の解体".into(),
            key: format!("dismantle/{}", self.no),
            name: self.label.clone(),
            detail: format!(
                "X {x:.0}　Y {y:.0}　Z {z:.0}　{note}素材の返却なし。反映後は設備番号が変わります。"
            ),
            value: "keep".into(),
            control: Control::Choice(Arc::new(vec![
                ("keep".to_owned(), "残す".to_owned()),
                (value, "解体する（素材返却なし）".to_owned()),
            ])),
        })
    }

    fn build_site(
        &self,
        d: &[u8],
        value: &str,
        tiles: &mut HashSet<Guid>,
    ) -> Result<(Guid, Point)> {
        if let Some(reason) = self.build_block() {
            anyhow::bail!("{reason}")
        }
        self.build_setting()
            .context("新設できる設備ではありません")?
            .check(value)?;
        let mut parts = value.split(',').map(str::trim);
        let mut coords = [0.; 3];
        for (i, v) in coords.iter_mut().enumerate() {
            *v = parts
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|n| n.is_finite() && n.abs() < 1e9 && (i == 2 || n.fract() == 0.))
                .context("X,Y は整数、接地Z は候補から指定してください")?;
        }
        ensure!(parts.next().is_none(), "X,Y,接地Z を指定してください");
        let (parent, at) = self.destination(coords, tiles)?;
        ensure!(
            !self
                .area
                .blocks
                .values()
                .any(|b| b.obstructs(at, self.size.0, self.size.1)),
            "新設位置の周囲と上階に空きを確保してください"
        );
        check_coordinates(d, HashMap::from([(bytes(at), 0)]))?;

        Ok((parent, at))
    }

    pub(in crate::save::structures) fn edit_piece(
        &self,
        d: &[u8],
        value: &str,
        remove: bool,
        inspect: impl FnOnce(&[u8]) -> Result<Vec<Entry>>,
    ) -> Result<Vec<u8>> {
        let mut tiles = HashSet::from([self.parent]);
        let site = if remove {
            self.remove_setting()
                .context("解体できない設備です")?
                .check(value)?;
            ensure!(value != "keep", "解体する設備を選択してください");
            check_coordinates(
                d,
                HashMap::from([(bytes(self.area.blocks[&self.place.id].pose.xyz), 1)]),
            )?;
            None
        } else {
            Some(self.build_site(d, value, &mut tiles)?)
        };
        let mut refs = self.place.references().collect::<HashMap<_, _>>();
        ensure!(
            refs.len() == 2 + usize::from(self.place.store.is_some()) && !refs.contains_key(&ZERO),
            "設備の参照を確認できません"
        );
        for tile in tiles {
            ensure!(
                refs.insert(tile, self.area.check_links(d, tile)?).is_none(),
                "支持材が重複しています"
            );
        }
        let world = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?
            .get("worldSaveData", "StructProperty:PalWorldSaveData")?
            .fields(d)?;
        let objects = world.get("MapObjectSaveData", "ArrayProperty:StructProperty")?;
        let (count, inner) = objects
            .reader(d)
            .array_tag("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
        ensure!(
            (remove || count < 100_000) && (1..=count).contains(&self.no),
            "建築物数が範囲外です"
        );
        let mut rows = inner.reader(d);
        for _ in 1..self.no {
            rows.fields()?;
        }
        let start = rows.offset();
        let f = rows.fields()?;
        let end = rows.offset();
        let (m, own_fields) = Self::template(d, &f, &self.place, &self.kind)?;
        let own = f.get(
            "ConcreteModel",
            "StructProperty:PalMapObjectConcreteModelSaveData",
        )?;
        let raw = own_fields.get("RawData", RAW)?;
        let c = raw.body.start + 4;
        let module_map = own_fields.get("ModuleMap", "MapProperty:EnumProperty:StructProperty")?;
        let mut patch = Patches::default();
        let store_patch = |patch: &mut Patches, id: Option<Guid>| -> Result<isize> {
            if let Some(chest) = &self.place.chest {
                chest.patch(d, world.get("ItemContainerSaveData", MAP)?, patch, id)
            } else {
                Ok(0)
            }
        };
        // The mapping already checked the four expected module types,
        // permissions, unlocked state and the container's association.
        let storage_key = if let Some(container) = self.place.store {
            ensure!(
                raw.body.len() == 60 && d[c + 36..raw.body.end] == [0; 20],
                "チェストの追加データは未対応です"
            );
            let (n, mut entries) = module_map.map(d)?;
            ensure!(n == 4, "収納設備の連動先が不明です");
            let mut offset = None;
            for _ in 0..n {
                let name = entries.string()?;
                let module = entries.fields()?;
                ensure!(
                    module.map.len() == 2 && module.get("CustomVersionData", RAW)?.body.len() == 28,
                    "収納設備の追加モジュールは扱えません"
                );
                if name == "EPalMapObjectConcreteModelModuleType::ItemContainer" {
                    let mut src = module.raw(d)?;
                    offset = Some(src.offset());
                    ensure!(src.take(16)? == container, "収納のIDが一致しません");
                }
            }
            entries.done()?;
            Some(offset.context("収納を参照できません")?)
        } else {
            ensure!(
                module_map.value::<8>(d)? == [0; 8]
                    && if self.kind == "Signboard" {
                        raw.body.len() >= 64
                    } else {
                        raw.body.len() == 40
                    },
                "設備の追加データが不明です"
            );
            None
        };
        let Some((parent, at)) = site else {
            let before = refs[&self.parent];
            verify_refs(d, refs)?;
            let offset = self.place.reverse;
            ensure!(
                d[offset..offset + 16] == self.place.id && d[offset + 16] == ATTACHED,
                "支持材の取付位置が一致しません"
            );
            patch.replace(offset..offset + 17, vec![]);
            self.area.resize(self.parent, -1, &mut patch)?;
            patch.length(objects.body.start, count, -1)?;
            patch.replace(start..end, vec![]);
            let storage_delta = store_patch(&mut patch, None)?;
            resize_with_containers(d, &mut patch, storage_delta)?;
            let result = patch.finish(d)?;
            inspect(&result)?;
            // The tile must lose exactly one reciprocal link. No other
            // object, active job or storage may still point to a removed ID.
            let mut expected = self
                .place
                .references()
                .map(|(id, _)| (id, 0))
                .collect::<HashMap<_, _>>();
            expected.insert(self.parent, before - 1);
            verify_refs(&result, expected)?;
            self.verify_removed(d, &result, count)?;
            return Ok(result);
        };
        let id: Guid = rand::random();
        let concrete: Guid = rand::random();
        let storage = storage_key.map(|_| rand::random::<Guid>());
        for guid in [id, concrete].into_iter().chain(storage) {
            ensure!(
                guid != ZERO && refs.insert(guid, 0).is_none(),
                "新規IDが重複しました"
            );
        }
        verify_refs(d, refs)?;
        let mut piece = Patches::default();
        if let Some((pos, key)) = storage_key.zip(storage) {
            piece.replace(pos..pos + 16, key.to_vec());
        }
        for (pos, key) in [
            (m, id),
            (m + 16, concrete),
            (c, concrete),
            (c + 16, id),
            (self.place.link + 9, parent),
        ] {
            piece.replace(pos..pos + 16, key.to_vec());
        }
        piece.replace(m + 104..m + 128, bytes(at).to_vec());
        if self.kind == "Signboard" {
            ensure!(raw.body.len() >= 64, "看板の形式が異なります");
            let delta = 64 - raw.body.len() as isize;
            piece.replace(c + 36..raw.body.end, vec![0; 24]);
            piece.length(raw.body.start, raw.body.len() - 4, delta)?;
            piece.resize(raw, delta)?;
            piece.resize(own, delta)?;
        }
        let row = piece.section(d, start..end)?;
        let tile = &self.area.tiles[&parent];
        let offset = self.area.blocks[&parent]
            .sockets
            .as_ref()
            .context("支持材に接続できません")?
            .start
            + 9
            + 17 * tile.children;
        let mut link = id.to_vec();
        link.push(ATTACHED);
        patch.replace(offset..offset, link);
        self.area.resize(parent, 1, &mut patch)?;
        patch.length(objects.body.start, count, 1)?;
        patch.replace(inner.body.end..inner.body.end, row);
        let storage_delta = store_patch(&mut patch, storage)?;
        resize_with_containers(d, &mut patch, storage_delta)?;
        let result = patch.finish(d)?;
        let after = inspect(&result)?;
        let find = |no| {
            after.iter().find_map(|entry| match &entry.field {
                Field::Move(t) if t.no == no => Some(t.as_ref()),
                _ => None,
            })
        };
        let new = find(count + 1).context("新設後の設備を照合できません")?;
        let old = find(self.no).context("見本の設備を照合できません")?;
        let pose = new
            .area
            .blocks
            .get(&id)
            .context("新設した設備のIDが一致しません")?
            .pose;
        let source = self.area.blocks[&self.place.id].pose;
        ensure!(
            old.place.id == self.place.id
                && old.place.concrete == self.place.concrete
                && old.place.store == self.place.store
                && new.place.store == storage
                && new.editable_piece()
                && old.parent == self.parent
                && old.area.blocks[&old.place.id].pose.xyz == source.xyz
                && new.kind == self.kind
                && new.place.id == id
                && new.place.concrete == concrete
                && new.parent == parent
                && new.base == self.base
                && pose.xyz == at
                && pose.cos == source.cos
                && pose.sin == source.sin,
            "設備の新規ID・配置・向き・所有情報が一致しません"
        );
        let links = new.area.check_links(&result, parent)?;
        let mut refs = new.place.references().collect::<HashMap<_, _>>();
        refs.insert(parent, links);
        verify_refs(&result, refs)?;
        Ok(result)
    }

    pub(in crate::save::structures) fn check_external(
        &self,
        w: &World,
        updates: &Updates,
    ) -> Result<()> {
        let files = w.files.as_ref().context("ワールドを開いてください")?;
        let ids = self
            .place
            .references()
            .map(|(id, _)| (id, 0))
            .collect::<HashMap<_, _>>();
        let extras = ["LocalData.sav", "LevelMeta.sav", "WorldOption.sav"]
            .into_iter()
            .map(Path::new)
            .filter(|p| files.contains(p));
        for path in files.players().chain(files.dimensions()).chain(extras) {
            let data = w.setting_read(updates, path)?;
            verify_refs(&data, ids.clone()).context("設備に他のファイルからの参照があります")?;
        }
        Ok(())
    }

    fn verify_removed(&self, d: &[u8], next: &[u8], count: usize) -> Result<()> {
        let world = gvas::open(next, "/Script/Pal.PalWorldSaveGame")?
            .get("worldSaveData", "StructProperty:PalWorldSaveData")?
            .fields(next)?;
        let (n, mut r) = world
            .get("MapObjectSaveData", "ArrayProperty:StructProperty")?
            .reader(next)
            .struct_array("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
        ensure!(n + 1 == count, "解体後の建築物数が一致しません");
        let support = &self.area.blocks[&self.parent];
        let target = support.no - usize::from(self.no < support.no);
        for _ in 1..target {
            r.fields()?;
        }
        let f = r.fields()?;
        let model = f
            .get("Model", "StructProperty:PalMapObjectModelSaveData")?
            .fields(next)?;
        ensure!(
            model.raw(next)?.take(16)? == self.parent,
            "解体後の支持材が異なります"
        );
        let link = model.get("Connector", CONNECTOR)?.fields(next)?;
        let range = support
            .sockets
            .clone()
            .context("支持材の参照がありません")?;
        let pos = self.place.reverse - range.start;
        let mut expected = d[range].to_vec();
        expected.drain(pos..pos + 17);
        expected[5..9]
            .copy_from_slice(&((self.area.tiles[&self.parent].children - 1) as u32).to_le_bytes());
        let mut actual = link.raw(next)?;
        ensure!(
            actual.take(expected.len())? == expected,
            "解体後に別の接続が変化しました"
        );
        actual.done()
    }
}

fn build_block(max: usize, total: usize, limit: usize, count: usize) -> Option<&'static str> {
    if max > 0 && total >= max {
        Some("拠点の建築数がワールド設定の上限に達しています")
    } else if limit > 0 && count >= limit {
        Some("同じ種類の設備が拠点内の設置上限に達しています")
    } else {
        None
    }
}
#[test]
fn building_caps_include_the_last_slot_and_exclude_unlimited_rules() {
    assert!(build_block(0, 99, 0, 30).is_none());
    assert!(build_block(100, 99, 4, 3).is_none());
    assert!(build_block(99, 99, 4, 3).is_some());
    assert!(build_block(100, 99, 3, 3).is_some());
}
