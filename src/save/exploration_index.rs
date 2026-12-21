//! Directory of typed world records. Only expose counts and payload sizes.
//! Unsupported or newly introduced data are never reinterpreted as writable.
use super::*;

fn label(key: &str) -> &str {
    match key {
        "CharacterSaveParameterMap" => "キャラクターとプレイヤー",
        "MapObjectSaveData" => "建築物と配置オブジェクト",
        "FoliageGridSaveDataMap" => "植生と採集物の区画",
        "MapObjectSpawnerInStageSaveData" => "フィールドの生成地点",
        "LevelObjectRecoverPartySaveData" => "手持ち回復オブジェクト",
        "LockGimmickSaveData" => "施錠ギミック",
        "WorkSaveData" => "作業と割り当て",
        "BaseCampSaveData" => "拠点",
        "ItemContainerSaveData" => "アイテムの保管容器",
        "DynamicItemSaveData" => "個別状態を持つアイテム",
        "CharacterContainerSaveData" => "手持ち・ボックス・拠点などの収納枠",
        "GroupSaveDataMap" => "ギルドと組織",
        "GuildExtraSaveDataMap" => "共同保管・研究・遠征",
        "CharacterParameterStorageSaveData" => "保管中のキャラクター情報",
        "GameTimeSaveData" => "ゲーム内日時・経過時間",
        "EnemyCampSaveData" => "敵の野営地",
        "DungeonPointMarkerSaveData" => "ダンジョンのマーカー",
        "DungeonSaveData" => "ダンジョン",
        "DungeonLevelVersion" => "ダンジョンのバージョン",
        "InvaderSaveData" => "拠点への襲撃",
        "OilrigSaveData" => "オイルリグ",
        "FixedWeaponDestroySaveData" => "固定設備の破壊記録",
        "SupplySaveData" => "補給物資",
        "WorldMetaSaveVersionBitMask" => "ワールドの互換性情報",
        "InLockerCharacterInstanceIDArray" => "次元ストレージの登録ID",
        _ => "未分類のワールド情報",
    }
}

impl Document<'_> {
    pub(super) fn directory(&mut self, world: &Fields) -> Result<()> {
        let mut entries = world.map.iter().collect::<Vec<_>>();
        entries.sort_by_key(|(_, tag)| tag.start_offset);
        for (key, tag) in entries {
            let count = if [
                "MapProperty:StructProperty:StructProperty",
                "SetProperty:StructProperty",
            ]
            .iter()
            .any(|ty| world.get(key, ty).is_ok())
            {
                tag.map(self.data).ok().map(|(n, _)| n)
            } else if world.get(key, "ArrayProperty:StructProperty").is_ok() {
                tag.reader(self.data).count(1_000_000).ok()
            } else {
                None
            };
            let size = tag.body.len();
            let bytes = if size >= 1 << 20 {
                format!("{:.2} MiB", size as f64 / (1 << 20) as f64)
            } else if size >= 1024 {
                format!("{:.1} KiB", size as f64 / 1024.)
            } else {
                format!("{size} B")
            };
            self.add(
                "保存内訳",
                &format!("directory/{key}"),
                label(key),
                format!("Level.sav　{key}　{bytes}"),
                count.map_or_else(|| "単一項目".to_owned(), |n| format!("{n} 件")),
                Control::ReadOnly,
            )?;
        }
        Ok(())
    }
}
