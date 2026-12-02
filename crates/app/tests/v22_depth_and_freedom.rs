use std::path::PathBuf;
use std::sync::Arc;

use tavern_adapter_kook::live_cards::render_story_turn_card;
use tavern_core::{AppConfig, GameEngine, RoomStore, ScenarioCatalog};
use tavern_domain::{
    AppliedTurnEffects, CheckSystem, DmStructuredReply, EngineResponse, IncomingMessage,
    PrivateWhisper, SuggestedCheck, apply_dm_reply, apply_story_progression,
    detect_plot_stall_slop, validate_scenario,
};
use tavern_infra_llm::{
    MockLlmProvider, parser::parse_dm_reply_checked, prompts::build_dm_messages,
};
use tavern_infra_sqlite::{FsScenarioCatalog, SqliteRoomStore};

fn v22_config() -> AppConfig {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.parent().unwrap().parent().unwrap().to_path_buf();
    let mut cfg = AppConfig::from_env().unwrap();
    cfg.scenarios_dir = workspace_root.join("scenarios");
    cfg.prompts_dir = workspace_root.join("prompts");
    cfg.exports_dir = std::env::temp_dir().join("tavern_v22_exports");
    cfg.allowed_channel_ids.clear();
    cfg
}

fn msg(channel_id: &str, user_id: &str, user_name: &str, content: &str) -> IncomingMessage {
    IncomingMessage {
        guild_id: Some("g_v22".into()),
        channel_id: channel_id.into(),
        user_id: user_id.into(),
        user_name: user_name.into(),
        content: content.into(),
        is_direct: false,
    }
}

#[test]
fn v22_null_fields_on_ending_turn_never_crash_or_swallow_ending() {
    let cfg = v22_config();
    let catalog = FsScenarioCatalog::load_from_dir(&cfg.scenarios_dir).unwrap();
    let sc = catalog.get("midnight_metro").unwrap();
    let store = SqliteRoomStore::open_in_memory().unwrap();
    let now = chrono::Utc::now();
    let room = tavern_domain::RoomState {
        channel_id: "ch_null".into(), guild_id: "g1".into(), scenario_id: sc.id.clone(),
        title: sc.name.clone(), location: "5号隐藏空车厢".into(), world_time: "00:29".into(),
        turn_number: 12, state_version: 13, turn_phase: tavern_domain::TurnPhase::Collecting,
        chat_mode: tavern_domain::ChatMode::Roleplay, narrative_style: tavern_domain::NarrativeStyle::Prose,
        manual_resolve: false, gm_user_id: "u1".into(), web_token: "tok".into(),
        clues: vec![], npc_states: vec![], suggested_actions: vec![], current_act: 3,
        world_flags: vec![], ended_id: None, ended_title: None, bulletins: vec![],
        clocks: tavern_domain::init_room_clocks(&sc), check_system: CheckSystem::TwoD6,
        last_rest_turn: 0, summary: String::new(), summary_upto_turn: 0, active: true,
        created_at: now, updated_at: now,
    };
    let _ = store;

    // Exact production failure mode from 2026-12-02: DeepSeek emits `null` for Vec/bool/nested fields on ending turns!
    let raw = r#"{
        "scene_title": "破晓回轨",
        "turn_outcome": "拉下紧急制动重返现实轨道",
        "narrative": "隧道壁闪过绿灯瞬间，你们合力拉下制动拉手，车厢灯光大亮，手机恢复了 5G 信号！",
        "private_whispers": null,
        "state_patches": [{"player_name": "小李", "hp_delta": null, "san_delta": 2, "add_items": null, "remove_items": [null, "应急扳手"]}],
        "new_clues": [null, "列车成功切回现实轨道"],
        "npc_updates": null,
        "world_time": "00:05",
        "location": "现实四号线站台",
        "suggested_actions": null,
        "suggested_check": null,
        "add_flags": null,
        "advance_act": null,
        "is_dialogue_beat": null,
        "trigger_ending_id": "ending_return_track",
        "world_bulletin": null,
        "reincarnation_echo": "四号线末班车玻璃上留着一抹温热栗子香。",
        "grant_inspiration": null,
        "clock_updates": null
    }"#;

    let (parsed, ok) = parse_dm_reply_checked(raw, &room);
    assert!(ok, "JSON with explicit null fields MUST parse cleanly without fallback!");
    assert_eq!(parsed.trigger_ending_id.as_deref(), Some("ending_return_track"));
    assert_eq!(parsed.new_clues, vec!["列车成功切回现实轨道"]);
    assert_eq!(parsed.state_patches.len(), 1);
    assert_eq!(parsed.state_patches[0].hp_delta, 0);
    assert_eq!(parsed.state_patches[0].san_delta, 2);
    assert_eq!(parsed.state_patches[0].remove_items, vec!["应急扳手"]);
    assert!(parsed.suggested_actions.is_empty());
    assert!(!parsed.advance_act);
}

#[test]
fn v22_private_whisper_never_leaks_into_public_clues() {
    let now = chrono::Utc::now();
    let mut room = tavern_domain::RoomState {
        channel_id: "ch_leak".into(), guild_id: "g1".into(), scenario_id: "midnight_metro".into(),
        title: "午夜四号线".into(), location: "4号车厢".into(), world_time: "00:08".into(),
        turn_number: 2, state_version: 3, turn_phase: tavern_domain::TurnPhase::Collecting,
        chat_mode: tavern_domain::ChatMode::Roleplay, narrative_style: tavern_domain::NarrativeStyle::Prose,
        manual_resolve: false, gm_user_id: "u1".into(), web_token: "tok".into(),
        clues: vec![], npc_states: vec![], suggested_actions: vec![], current_act: 1,
        world_flags: vec![], ended_id: None, ended_title: None, bulletins: vec![],
        clocks: vec![], check_system: CheckSystem::TwoD6, last_rest_turn: 0,
        summary: String::new(), summary_upto_turn: 0, active: true, created_at: now, updated_at: now,
    };
    let mut players = vec![
        tavern_domain::Player {
            channel_id: "ch_leak".into(), user_id: "u1".into(), character_name: "魂芳白".into(),
            role_desc: "博主".into(), traits: vec![], hp: 10, max_hp: 10, san: 10, max_san: 10,
            inventory: vec![], status_note: String::new(), is_afk: false,
            stats: Default::default(), location: "4号车厢".into(), dnd: Default::default(),
        },
        tavern_domain::Player {
            channel_id: "ch_leak".into(), user_id: "u2".into(), character_name: "有时太闲".into(),
            role_desc: "程序员".into(), traits: vec![], hp: 10, max_hp: 10, san: 10, max_san: 10,
            inventory: vec![], status_note: String::new(), is_afk: false,
            stats: Default::default(), location: "4号车厢".into(), dnd: Default::default(),
        },
    ];
    let reply = DmStructuredReply {
        scene_title: "栗子阿婆的暗示".into(),
        turn_outcome: "阿婆塞给魂芳白秘密纸条".into(),
        narrative: "阿婆微笑着把一袋温热糖炒栗子递给魂芳白，指尖顺手夹进了一张折好的小纸条。".into(),
        private_whispers: vec![PrivateWhisper {
            player_name: "魂芳白".into(),
            secret: "穿蓝衣查票的不是人，别把交通卡给他！车尾还有隐藏的5号老车厢，车头有真调度录音。".into(),
        }],
        new_clues: vec![
            "阿婆黄纸条写着：穿蓝衣查票的不是人，别把交通卡给他，车尾有5号车厢".into(), // MUST BE DROPPED!
            "4号车厢尾排座椅下锁着一只失物招领应急箱".into(), // Genuine public clue MUST BE KEPT!
        ],
        ..Default::default()
    };

    let effects = apply_dm_reply(&mut room, &mut players, &reply);
    assert_eq!(effects.direct_messages.len(), 1);
    assert_eq!(room.clues, vec!["4号车厢尾排座椅下锁着一只失物招领应急箱"]);
    assert!(!effects.state_changes.iter().any(|s| s.contains("蓝衣查票")));
}

#[tokio::test]
async fn v22_free_five_stat_check_picker_and_dialogue_beat_clock_protection() {
    let cfg = v22_config();
    let catalog = Arc::new(FsScenarioCatalog::load_from_dir(&cfg.scenarios_dir).unwrap());
    let store = Arc::new(SqliteRoomStore::open_in_memory().unwrap());
    let engine = GameEngine::new(
        cfg.clone(),
        store.clone(),
        catalog.clone(),
        Arc::new(MockLlmProvider),
    );

    // 1. Validate all 4 enriched built-in scenarios have unhurried clocks & always-active item synergy lore
    for id in ["ember_tavern", "fog_manor", "midnight_metro", "sunforge_keep"] {
        let sc = catalog.get(id).expect("scenario should load");
        validate_scenario(&sc).unwrap_or_else(|e| panic!("{id} failed validation: {e:?}"));
        let threat = sc.clocks.iter().find(|c| c.kind == tavern_domain::ClockKind::Threat).unwrap();
        assert_eq!(threat.auto_tick_every, 0, "{id} threat clock must NOT passively auto-tick");
        assert!(threat.segments >= 10, "{id} threat clock should have >= 10 segments");
    }

    // 2. Start ember_tavern, pick Gear Mechanic (+2 Agility, +2 Investigate, -1 Social)
    let _ = engine.handle_message(msg("ch_v22", "u1", "小红", "/start ember_tavern")).await.unwrap();
    let _ = engine
        .handle_button_in_guild(Some("g_v22"), "ch_v22", "u1", "小红", "tavern:pickrole:ch_v22:0")
        .await
        .unwrap();

    // StoryTurn card with DM suggesting Social STILL shows `🎯 自选五维检定` alongside `🗣️ 交涉检定`!
    let fake_turn = EngineResponse::StoryTurn {
        channel_id: "ch_v22".into(),
        turn_number: 1,
        scene_title: "酒馆套话".into(),
        location: "余烬酒馆大厅".into(),
        world_time: "21:05".into(),
        act_badge: Some("第 1/3 幕".into()),
        narrative: "老雷恩皱眉看着你们。".into(),
        state_changes: vec![],
        whisper_hints: vec![],
        suggested_actions: vec!["老雷恩：可套话、交易或施压".into()],
        suggested_check: Some(SuggestedCheck { stat: "交涉".into(), reason: "说服老雷恩".into(), dc: None }),
        world_bulletin: None,
        ending_reached: None,
        direct_messages: vec![],
    };
    let hud = engine.get_live_story_hud("ch_v22").unwrap().unwrap();
    let card_json = render_story_turn_card(&fake_turn, Some(&hud), false);
    assert!(card_json.contains("tavern:check:ch_v22:social"), "recommended check button present");
    assert!(card_json.contains("tavern:check_menu:ch_v22"), "free 5-stat picker button MUST be present");
    assert!(card_json.contains("🎯 自选五维检定"));

    // Clicking `tavern:check_menu:ch_v22` returns personal PrivateNotice with all 5 stats + real modifiers!
    let menu_resp = engine
        .handle_button_in_guild(Some("g_v22"), "ch_v22", "u1", "小红", "tavern:check_menu:ch_v22")
        .await
        .unwrap();
    let EngineResponse::PrivateNotice { user_id, title, actions, .. } = menu_resp else {
        panic!("expected PrivateNotice check picker menu");
    };
    assert_eq!(user_id, "u1");
    assert!(title.contains("自选五维检定"));
    assert_eq!(actions.len(), 6, "5 stats + 1 raw dice button");
    assert!(actions.iter().any(|b| b.value == "tavern:check:ch_v22:agility" && b.label.contains("+2")));
    assert!(actions.iter().any(|b| b.value == "tavern:check:ch_v22:social" && b.label.contains("-1")));
    assert!(actions.iter().any(|b| b.value == "tavern:roll:ch_v22:2d6"));

    // Bare `/check` in channel ALSO pops up the clickable 5-stat menu!
    let bare_check = engine.handle_message(msg("ch_v22", "u1", "小红", "/check")).await.unwrap();
    assert!(matches!(bare_check, EngineResponse::PrivateNotice { actions, .. } if actions.len() == 6));

    // Player clicks Agility directly even though DM suggested Social!
    let agi_roll = engine
        .handle_button_in_guild(Some("g_v22"), "ch_v22", "u1", "小红", "tavern:check:ch_v22:agility")
        .await
        .unwrap();
    let EngineResponse::Notice { title: roll_title, .. } = agi_roll else {
        panic!("expected Agility check Notice");
    };
    assert!(roll_title.contains("敏捷检定"));

    // 3. Dialogue beat protection: even if a legacy room has `auto_tick_every: 2`, `is_dialogue_beat: true` skips auto-tick!
    let sc = catalog.get("ember_tavern").unwrap();
    let mut room = store.get_room("ch_v22").unwrap().unwrap();
    let mut players = store.list_players("ch_v22").unwrap();
    room.clocks[0].auto_tick_every = 2;
    let dialogue_reply = DmStructuredReply {
        scene_title: "酒馆闲谈".into(),
        turn_outcome: "向老雷恩打听港口近况并了解酒馆规矩".into(),
        narrative: "老雷恩一边擦着铜杯一边给你讲了灰烬港最近三夜起星雾的怪事，顺口提醒这大厅里不许动粗。他瞥了眼悬赏板，显然对白鸦的来路还有所保留，正等着看你们有没有真本事再决定要不要多说。你们注意到壁炉旁的旅人们也都在竖着耳朵听这边的动静，酒馆里的气氛渐渐热络起来。".into(),
        is_dialogue_beat: true,
        ..Default::default()
    };
    assert!(!detect_plot_stall_slop(&dialogue_reply, &room), "substantive dialogue beat must NOT be flagged as stall");
    let mut fx = AppliedTurnEffects::default();
    let _ = apply_story_progression(&mut room, &mut players, &sc, &dialogue_reply, 2, &mut fx);
    assert_eq!(room.clocks[0].filled, 0, "dialogue beat MUST NOT trigger passive threat auto-tick!");

    // 4. Act 1 prompt suppresses ending-summary spoilers even if text mentions "午夜/停机/结局"
    let act1_actions = vec![tavern_domain::PendingAction {
        channel_id: "ch_v22".into(),
        target_turn: 2,
        user_id: "u1".into(),
        character_name: players[0].character_name.clone(),
        action_text: "我问老雷恩午夜钟声和停机结局怎么回事".into(),
        roll_notes: vec![],
        updated_at: chrono::Utc::now(),
    }];
    let act1_msgs = build_dm_messages(&cfg.prompts_dir, &sc, &room, &players, &[], &act1_actions, &[]);
    let act1_user = &act1_msgs.last().unwrap().content;
    assert!(
        !act1_user.contains("### 午夜钟声与三种终局收束"),
        "Act 1 dynamic lore must NOT dump ending-summary lore prematurely"
    );
}
