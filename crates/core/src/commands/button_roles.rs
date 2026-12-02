use anyhow::Result;
use tavern_domain::{
    CardTheme, CheckSystem, EngineResponse, IncomingMessage, PrivateButton, RoomEvent, StatKind,
};

use crate::commands::check::ended_room_notice;
use crate::commands::party_helpers::{build_drop_in_briefing, ensure_player};
use crate::engine::GameEngine;

pub fn cmd_role_menu(engine: &GameEngine, channel_id: &str) -> Result<EngineResponse> {
    let Some(room) = engine.store.get_room(channel_id)? else {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 还没开团呢".to_string(),
            body: "先点绿色按钮开启剧本，再挑选心仪职业上桌喵！".to_string(),
            theme: CardTheme::Info,
            show_actions: false,
        });
    };
    if !room.active {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 当前房间已归档".to_string(),
            body: "请点「📚 换剧本」开启新冒险喵！".to_string(),
            theme: CardTheme::Info,
            show_actions: false,
        });
    }
    if let Some(notice) = ended_room_notice(&room) {
        return Ok(notice);
    }
    let Some(scenario) = engine.scenarios.get(&room.scenario_id) else {
        return Ok(EngineResponse::Notice {
            title: "❌ 找不到剧本配置".to_string(),
            body: "剧本文件缺失，请通知房主检查。".to_string(),
            theme: CardTheme::Danger,
            show_actions: false,
        });
    };
    if scenario.preset_roles.is_empty() {
        return Ok(EngineResponse::Notice {
            title: "🎭 当前剧本未配置预设职业".to_string(),
            body: "直接发送 `/join 角色名 职业 | 特质1,特质2` 自由捏人即可喵！".to_string(),
            theme: CardTheme::Info,
            show_actions: true,
        });
    }
    Ok(EngineResponse::RolePicker {
        channel_id: channel_id.to_string(),
        scenario_name: scenario.name,
        roles: scenario.preset_roles,
    })
}

pub fn handle_quick_join(engine: &GameEngine, msg: &IncomingMessage) -> Result<EngineResponse> {
    let Some(room) = engine.store.get_room(&msg.channel_id)? else {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 还没开团呢".to_string(),
            body: "先点上方的「▶️ 开启剧本」按钮开一桌，再点快速入团喵！".to_string(),
            theme: CardTheme::Info,
            show_actions: false,
        });
    };
    if !room.active {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 当前房间已归档".to_string(),
            body: "请点「📚 换剧本」开启新冒险喵！".to_string(),
            theme: CardTheme::Info,
            show_actions: false,
        });
    }
    if let Some(notice) = ended_room_notice(&room) {
        return Ok(notice);
    }
    let Some(scenario) = engine.scenarios.get(&room.scenario_id) else {
        return Ok(EngineResponse::Ignore);
    };
    let existed = engine.store.get_player(&msg.channel_id, &msg.user_id)?.is_some();
    let Some(player) = engine.store.ensure_player_atomic(
        &msg.channel_id,
        &msg.user_id,
        &msg.user_name,
        &scenario.player_defaults,
    )?
    else {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 当前房间已结束或归档".to_string(),
            body: "请重新开启新冒险后再入团。".to_string(),
            theme: CardTheme::Info,
            show_actions: false,
        });
    };
    engine.emit_event(RoomEvent::RoomUpdated {
        channel_id: msg.channel_id.clone(),
        turn_number: room.turn_number,
    });
    if !existed && room.turn_number >= 1 {
        return Ok(build_drop_in_briefing(engine, &room, &scenario, &player, &msg.user_id));
    }
    Ok(EngineResponse::Notice {
        title: format!("⚔️ 已就位：{}", player.character_name),
        body: format!(
            "职业：**{}** ｜ 📊 {}\n❤️ HP {}/{} ｜ 🧠 SAN {}/{}\n\n想挑带专属装备的预设职业，点面板里的「🎭 选职业入团」即可；直接打人话或点 ①②③ 即可行动！",
            player.role_desc,
            player.stats.format_inline(),
            player.hp,
            player.max_hp,
            player.san,
            player.max_san
        ),
        theme: CardTheme::Success,
        show_actions: true,
    })
}

pub fn handle_pick_role(
    engine: &GameEngine,
    msg: &IncomingMessage,
    idx: usize,
) -> Result<EngineResponse> {
    let Some(room) = engine.store.get_room(&msg.channel_id)? else {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 还没开团呢".to_string(),
            body: "请先开启剧本再选职业喵！".to_string(),
            theme: CardTheme::Warning,
            show_actions: false,
        });
    };
    if !room.active {
        return Ok(EngineResponse::Notice {
            title: "ℹ️ 当前房间已归档".to_string(),
            body: "请重新开启新剧本喵！".to_string(),
            theme: CardTheme::Warning,
            show_actions: false,
        });
    }
    if let Some(notice) = ended_room_notice(&room) {
        return Ok(notice);
    }
    let Some(scenario) = engine.scenarios.get(&room.scenario_id) else {
        return Ok(EngineResponse::Ignore);
    };
    let Some(preset) = scenario.preset_roles.get(idx) else {
        return Ok(EngineResponse::Ignore);
    };

    let Some((player, switched)) = engine.store.pick_role_atomic(
        &msg.channel_id,
        &msg.user_id,
        &msg.user_name,
        preset,
        &scenario.player_defaults,
    )?
    else {
        return Ok(EngineResponse::Notice {
            title: "⏳ 当前房间暂不可选职业".to_string(),
            body: "房间正在结算中、已结束或已归档，请稍后再试或开启新冒险。".to_string(),
            theme: CardTheme::Warning,
            show_actions: false,
        });
    };

    engine.emit_event(RoomEvent::RoomUpdated {
        channel_id: msg.channel_id.clone(),
        turn_number: room.turn_number,
    });

    if switched {
        return Ok(EngineResponse::Notice {
            title: format!("🎭 职业已切换：{} · {}", player.character_name, preset.name),
            body: format!(
                "🏷️ 新特质：{}\n📊 五维属性：{}\n❤️ 当前 HP {}/{} ｜ 🧠 SAN {}/{}（开局第 0 轮可重选属性与技能；开打后仅更新称谓与特质，保留血量、背包与已成长数值喵！）",
                preset.traits.join(" / "),
                player.stats.format_inline(),
                player.hp,
                player.max_hp,
                player.san,
                player.max_san
            ),
            theme: CardTheme::Success,
            show_actions: true,
        });
    }

    if !switched && room.turn_number >= 1 {
        return Ok(build_drop_in_briefing(engine, &room, &scenario, &player, &msg.user_id));
    }

    let mut extra = String::new();
    if !player.dnd.proficient_skills.is_empty() {
        extra.push_str(&format!("\n🎓 熟练技能：{}", player.dnd.proficient_skills.join(" · ")));
    }
    if !player.dnd.abilities.is_empty() {
        let abs = player
            .dnd
            .abilities
            .iter()
            .map(|a| format!("{}({}/{})", a.name, a.uses_left, a.max_uses))
            .collect::<Vec<_>>()
            .join("、");
        extra.push_str(&format!("\n✨ 招牌技（`/skill`）：{abs}"));
    }
    Ok(EngineResponse::Notice {
        title: format!("⚔️ 一键选卡入团成功：{}（{}）", player.character_name, preset.name),
        body: format!(
            "🏷️ 特质：**{}**\n📊 五维属性：{}\n❤️ HP {}/{} ｜ 🧠 SAN {}/{}{extra}\n🎒 初始行囊（含职业专属装备）：{}\n\n参考剧情卡里的切入焦点直接打人话即可行动，随时可点「🎯 自选五维检定」自由掷骰喵！",
            preset.traits.join(" / "),
            player.stats.format_inline(),
            player.hp,
            player.max_hp,
            player.san,
            player.max_san,
            player.inventory.join(" · ")
        ),
        theme: CardTheme::Success,
        show_actions: true,
    })
}

/// Interactive per-user 5-stat check picker (`tavern:check_menu:{ch}` or bare `/check`).
/// Displays the caller's actual stat modifiers on clickable buttons so players are NEVER locked
/// to the DM's single `suggested_check`.
pub fn cmd_check_menu(engine: &GameEngine, msg: &IncomingMessage) -> Result<EngineResponse> {
    let Some(room) = engine.store.get_room(&msg.channel_id)? else {
        return Ok(EngineResponse::PrivateNotice {
            user_id: msg.user_id.clone(),
            title: "ℹ️ 当前频道尚未开团".into(),
            body: "先开启一桌剧本，再进行属性检定喵！".into(),
            actions: Vec::new(),
        });
    };
    if !room.active || room.ended_id.is_some() {
        return Ok(EngineResponse::PrivateNotice {
            user_id: msg.user_id.clone(),
            title: "ℹ️ 当前房间已结束或归档".into(),
            body: "本局已收束，无法再绑定新检定喵。".into(),
            actions: Vec::new(),
        });
    }
    let Some(scenario) = engine.scenarios.get(&room.scenario_id) else {
        return Ok(EngineResponse::PrivateNotice {
            user_id: msg.user_id.clone(),
            title: "❌ 剧本配置缺失".into(),
            body: format!("找不到剧本 `{}`。", room.scenario_id),
            actions: Vec::new(),
        });
    };
    let Some(player) = ensure_player(engine, msg, &scenario)? else {
        return Ok(EngineResponse::PrivateNotice {
            user_id: msg.user_id.clone(),
            title: "ℹ️ 当前房间不可操作".into(),
            body: "房间已结束或被重置，请重新开团。".into(),
            actions: Vec::new(),
        });
    };

    let ch = &msg.channel_id;
    let mut actions: Vec<PrivateButton> = StatKind::ALL
        .iter()
        .map(|stat| {
            let m = player.stats.get(*stat);
            let m_str = if m >= 0 { format!("+{m}") } else { format!("{m}") };
            PrivateButton {
                label: format!("{} {} ({m_str})", stat.icon(), stat.short_name()),
                value: format!("tavern:check:{ch}:{}", stat.key()),
                theme: CardTheme::Primary,
            }
        })
        .collect();
    let (raw_expr, raw_label) = match room.check_system {
        CheckSystem::TwoD6 => ("2d6", "🎲 纯掷 2d6"),
        CheckSystem::D20 => ("1d20", "🎲 纯掷 d20"),
        CheckSystem::D100 => ("1d100", "🎲 纯掷 d100"),
    };
    actions.push(PrivateButton {
        label: raw_label.into(),
        value: format!("tavern:roll:{ch}:{raw_expr}"),
        theme: CardTheme::Secondary,
    });
    let inspire_tip = if player.dnd.inspiration {
        "\n🌟 你当前持有 **激励点**！发 `/check <属性> inspire` 可消耗激励获得优势。"
    } else {
        ""
    };
    Ok(EngineResponse::PrivateNotice {
        user_id: msg.user_id.clone(),
        title: format!(
            "🎯 自选五维检定 · {}（{}）",
            player.character_name,
            room.check_system.short_badge()
        ),
        body: format!(
            "**你的五维**：{}\n**当前体系**：{}{inspire_tip}\n\n想检定哪项属性直接点下面按钮，自动带入你的真实加值并绑定本轮行动（想加优劣势/DC 可手打 `/check 敏捷 adv` 或 `/check 侦查 dc14`）喵！",
            player.stats.format_inline(),
            room.check_system.prompt_guide()
        ),
        actions,
    })
}
