use anyhow::Result;
use tavern_domain::{
    CardTheme, ChatMode, EngineResponse, IncomingMessage, NarrativeStyle, PrivateButton, StatKind,
};

use crate::commands::{
    button_roles, check, dnd, export, m1, party, resolve_authoritative_guild, room, table, turn,
    will_likely_resolve_turn, workshop,
};
use crate::engine::GameEngine;

pub async fn dispatch_button(
    engine: &GameEngine,
    guild_id: Option<&str>,
    channel_id: &str,
    user_id: &str,
    user_name: &str,
    value: &str,
) -> Result<EngineResponse> {
    let effective_guild = resolve_authoritative_guild(engine, guild_id, channel_id)?;
    if !table::is_channel_allowed_or_managed(engine, effective_guild.as_deref(), channel_id) {
        return Ok(EngineResponse::Ignore);
    }
    if let Some(gid) = effective_guild.as_deref().filter(|s| !s.is_empty()) {
        let _ = engine.store.backfill_room_guild_id(channel_id, gid);
    }

    let parts: Vec<&str> = value.splitn(5, ':').collect();
    if parts.len() < 2 || parts[0] != "tavern" {
        return Ok(EngineResponse::Ignore);
    }
    let action = parts[1];
    let mk_msg = |content: String| IncomingMessage {
        guild_id: effective_guild.clone(),
        channel_id: channel_id.to_string(),
        user_id: user_id.to_string(),
        user_name: user_name.to_string(),
        content,
        is_direct: false,
    };
    if parts.len() == 2 {
        return match action {
            "menu" => Ok(room::cmd_list_scenarios(engine, channel_id)),
            "endings" => check::cmd_endings(engine, &mk_msg("/endings".into())),
            "help" => Ok(room::cmd_help()),
            "store" => Ok(workshop::cmd_store(engine, channel_id, "")),
            "workshop" => workshop::cmd_workshop(engine, &mk_msg("/workshop".into()), "").await,
            _ => Ok(EngineResponse::Ignore),
        };
    }
    let payload_chan = parts[2];
    if payload_chan.is_empty() || payload_chan != channel_id {
        return Ok(EngineResponse::Ignore);
    }

    match action {
        "resolve" => turn::resolve_turn(engine, channel_id).await,
        "status" => room::cmd_status(engine, channel_id),
        "story" | "summary" | "recap" => room::cmd_summary(engine, channel_id, Some(user_id)),
        "undo" => turn::cmd_undo(engine, channel_id),
        "cost" => m1::cmd_cost(engine, channel_id),
        "web" => m1::cmd_web(engine, channel_id),
        "me" => check::cmd_me(engine, &mk_msg("/me".into())),
        "endings" => check::cmd_endings(engine, &mk_msg("/endings".into())),
        "help" => Ok(room::cmd_help()),
        "menu" => Ok(room::cmd_list_scenarios(engine, channel_id)),
        "tables" => table::cmd_tables(engine, &mk_msg("/tables".into())),
        "table" => {
            let scenario_id = parts.get(3).copied().unwrap_or("").trim();
            table::cmd_table(engine, &mk_msg(format!("/table {scenario_id}")), scenario_id)
        }
        "close_table_ask" => table::handle_close_table_ask(engine, &mk_msg("/closetable".into())),
        "close_table_confirm" => {
            table::handle_close_table_confirm(engine, &mk_msg("/closetable".into()))
        }
        "toggle_pause" => table::cmd_pause(engine, channel_id, ""),
        "rolemenu" | "roles" => button_roles::cmd_role_menu(engine, channel_id),
        "export" => export::cmd_export(engine, channel_id, false),
        "start" => {
            let scenario_id = parts.get(3).copied().unwrap_or("").trim();
            room::cmd_start(engine, &mk_msg(format!("/start {scenario_id}")), scenario_id)
        }
        "quickjoin" => button_roles::handle_quick_join(engine, &mk_msg("/join".into())),
        "pickrole" => {
            let Some(idx) = parts.get(3).and_then(|s| s.parse::<usize>().ok()) else {
                return Ok(EngineResponse::Ignore);
            };
            button_roles::handle_pick_role(engine, &mk_msg("/join".into()), idx)
        }
        "whisper" => m1::cmd_whisper(engine, &mk_msg("/whisper".into())),
        "afk" => m1::cmd_afk(engine, &mk_msg("/afk".into())).await,
        "leave" => m1::cmd_leave(engine, &mk_msg("/leave".into())),
        "reset_ask" => handle_reset_ask(engine, &mk_msg("/reset".into())),
        "reset_confirm" => room::cmd_reset(engine, &mk_msg("/reset".into())),
        "roll" => {
            let expr = parts.get(3).copied().unwrap_or("");
            if !matches!(expr, "2d6" | "1d100" | "1d20") {
                return Ok(EngineResponse::Ignore);
            }
            party::cmd_roll(engine, &mk_msg(format!("/roll {expr}")), expr)
        }
        "check_menu" => button_roles::cmd_check_menu(engine, &mk_msg("/check".into())),
        "check" => {
            let stat_raw = parts.get(3).copied().unwrap_or("");
            let Some(stat) = StatKind::parse(stat_raw) else {
                return Ok(EngineResponse::Ignore);
            };
            let dc_arg = parts
                .get(4)
                .and_then(|s| s.parse::<i32>().ok())
                .map(|d| format!(" dc{}", d.clamp(5, 25)))
                .unwrap_or_default();
            let arg_str = format!("{}{dc_arg}", stat.key());
            check::cmd_check(engine, &mk_msg(format!("/check {arg_str}")), &arg_str)
        }
        "rest" => {
            let kind = parts.get(3).copied().unwrap_or("short");
            dnd::cmd_rest(engine, &mk_msg(format!("/rest {kind}")), kind)
        }
        "skill" => {
            let idx = parts.get(3).copied().unwrap_or("").trim();
            dnd::cmd_skill(engine, &mk_msg(format!("/skill {idx}")), idx)
        }
        "lv_menu" => dnd::cmd_levelup(engine, &mk_msg("/levelup".into()), ""),
        "lv" => {
            let choice = parts.get(3).copied().unwrap_or("").trim();
            if !matches!(
                choice,
                "hp" | "charge" | "body" | "agility" | "investigate" | "social" | "insight"
            ) {
                return Ok(EngineResponse::Ignore);
            }
            dnd::cmd_levelup(engine, &mk_msg(format!("/levelup {choice}")), choice)
        }
        "store" => {
            let pack_id = parts.get(3).copied().unwrap_or("").trim();
            Ok(workshop::cmd_store(engine, channel_id, pack_id))
        }
        "ws" => {
            let sub = parts.get(3).copied().unwrap_or("desk").trim();
            let extra = parts.get(4).copied().unwrap_or("").trim();
            let arg = if extra.is_empty() { sub.to_string() } else { format!("{sub} {extra}") };
            workshop::cmd_workshop(engine, &mk_msg(format!("/workshop {arg}")), &arg).await
        }
        "pick" => Ok(EngineResponse::PrivateNotice {
            user_id: user_id.to_string(),
            title: "💡 快捷选择题已升级为自由行动".into(),
            body: "v2.1 起不再限制于固定选项按钮啦！请参考最新剧情卡里的「眼下可切入焦点」，直接在频道打人话描述你的想法或行动（任何脑洞/掀桌都行）喵！".into(),
            actions: Vec::new(),
        }),
        "toggle_mode" => handle_toggle_mode(engine, channel_id),
        "toggle_style" => handle_toggle_style(engine, channel_id),
        _ => Ok(EngineResponse::Ignore),
    }
}

pub fn will_button_likely_resolve_turn(
    engine: &GameEngine,
    guild_id: Option<&str>,
    channel_id: &str,
    user_id: &str,
    value: &str,
) -> bool {
    let parts: Vec<&str> = value.splitn(5, ':').collect();
    if parts.len() < 3 || parts[0] != "tavern" || parts[2] != channel_id {
        return false;
    }
    match parts[1] {
        "resolve" => will_likely_resolve_turn(engine, guild_id, channel_id, user_id, "/go", false),
        "afk" => will_likely_resolve_turn(engine, guild_id, channel_id, user_id, "/afk", false),
        "ws" if matches!(parts.get(3).copied(), Some("forge" | "gen" | "锻造" | "生成")) => {
            will_likely_resolve_turn(engine, guild_id, channel_id, user_id, "/workshop forge", false)
        }
        _ => false,
    }
}

fn handle_toggle_mode(engine: &GameEngine, channel_id: &str) -> Result<EngineResponse> {
    let Some(room) = engine.store.get_room(channel_id)? else {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 还没开团".to_string(),
            body: "请先开团后再切换说话模式喵。".to_string(),
            theme: CardTheme::Warning,
            show_actions: false,
        });
    };
    let next = match room.chat_mode {
        ChatMode::Roleplay => "strict",
        ChatMode::Strict => "rp",
    };
    room::cmd_mode(engine, channel_id, next)
}

fn handle_toggle_style(engine: &GameEngine, channel_id: &str) -> Result<EngineResponse> {
    let Some(room) = engine.store.get_room(channel_id)? else {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 还没开团".to_string(),
            body: "请先开团后再切换叙事档位喵。".to_string(),
            theme: CardTheme::Warning,
            show_actions: false,
        });
    };
    let next = match room.narrative_style {
        NarrativeStyle::Voice => "prose",
        NarrativeStyle::Prose => "voice",
    };
    m1::cmd_style(engine, channel_id, next)
}

fn handle_reset_ask(engine: &GameEngine, msg: &IncomingMessage) -> Result<EngineResponse> {
    let Some(room) = engine.store.get_room(&msg.channel_id)? else {
        return Ok(EngineResponse::PrivateNotice {
            user_id: msg.user_id.clone(),
            title: "ℹ️ 当前频道没有进行中的剧本".into(),
            body: "房间本来就是空的，随时可以点「📚 换剧本」或发 `/start` 开新桌喵！".into(),
            actions: vec![PrivateButton {
                label: "📚 挑选新剧本".into(),
                value: format!("tavern:menu:{}", msg.channel_id),
                theme: CardTheme::Success,
            }],
        });
    };
    if !engine.cfg.is_gm_or_admin(&msg.user_id, &room.gm_user_id) {
        return Ok(EngineResponse::PrivateNotice {
            user_id: msg.user_id.clone(),
            title: "🔒 仅房主或管理员可结束整局".into(),
            body: format!(
                "《{}》正在进行中，结束整局清空进度需要由开团房主或管理员操作。\n如果你本人有事想先撤，可以点下方按钮单独退团离桌，不影响队友继续玩喵！",
                room.title
            ),
            actions: vec![PrivateButton {
                label: "🚪 仅自己退团离桌".into(),
                value: format!("tavern:leave:{}", msg.channel_id),
                theme: CardTheme::Warning,
            }],
        });
    }
    Ok(EngineResponse::PrivateNotice {
        user_id: msg.user_id.clone(),
        title: format!("⚠️ 确认结束《{}》并清桌？", room.title),
        body: format!(
            "当前进度：第 **{}** 回合。\n确认后将清空本频道的当前冒险进度并撤掉旧卡按钮，随后可直接重新选本开局喵！（若想留纪念，可先点「📜 先发战报墙」）",
            room.turn_number
        ),
        actions: vec![
            PrivateButton {
                label: "🛑 确认结束并清桌".into(),
                value: format!("tavern:reset_confirm:{}", msg.channel_id),
                theme: CardTheme::Danger,
            },
            PrivateButton {
                label: "📜 先发战报墙".into(),
                value: format!("tavern:export:{}", msg.channel_id),
                theme: CardTheme::Success,
            },
        ],
    })
}
