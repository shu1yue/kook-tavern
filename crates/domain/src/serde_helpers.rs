use std::collections::HashSet;

use serde::{Deserialize, Deserializer};

use crate::protocol::PrivateWhisper;

/// Deserializes JSON `null` (or missing field with `#[serde(default)]`) as `T::default()`.
/// Prevents DeepSeek/LLM responses emitting `"advance_act": null` or `"scene_title": null`
/// from crashing structured deserialization and dropping ending/state fields.
pub fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Deserializes JSON `null` as an empty `Vec` AND silently drops stray `null` elements
/// inside arrays (e.g. `"suggested_actions": null` or `"new_clues": [null, "真相"]`).
pub fn null_as_vec_skip_nulls<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let opt = Option::<Vec<Option<T>>>::deserialize(deserializer)?;
    Ok(opt
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .collect())
}

fn normalize_leak_text(raw: &str) -> String {
    raw.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '，' | '。'
                        | '、'
                        | '！'
                        | '？'
                        | '：'
                        | '；'
                        | '「'
                        | '」'
                        | '『'
                        | '』'
                        | '“'
                        | '”'
                        | '‘'
                        | '’'
                        | '（'
                        | '）'
                        | '('
                        | ')'
                        | '【'
                        | '】'
                        | '《'
                        | '》'
                        | '—'
                        | '-'
                        | '·'
                        | '…'
                        | '.'
                        | ','
                        | '!'
                        | '?'
                        | ':'
                        | ';'
                        | '"'
                        | '\''
                )
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Deterministic server-side guard: detects when the LLM echoes a `private_whispers` secret
/// into public `new_clues` on the same turn so secret notes NEVER leak onto the public board.
pub fn clue_leaks_whisper(clue: &str, whispers: &[PrivateWhisper]) -> bool {
    if whispers.is_empty() {
        return false;
    }
    let norm_clue = normalize_leak_text(clue);
    let clue_chars: Vec<char> = norm_clue.chars().collect();
    if clue_chars.len() < 4 {
        return false;
    }

    for w in whispers {
        let norm_secret = normalize_leak_text(&w.secret);
        let secret_len = norm_secret.chars().count();
        if secret_len < 4 {
            continue;
        }
        if norm_secret.contains(&norm_clue) || norm_clue.contains(&norm_secret) {
            return true;
        }
        if clue_chars.len() >= 7 {
            for win in clue_chars.windows(7) {
                let span: String = win.iter().collect();
                if norm_secret.contains(&span) {
                    return true;
                }
            }
        }
        if clue_chars.len() >= 6 {
            let mut trigrams = HashSet::new();
            for win in clue_chars.windows(3) {
                trigrams.insert(win.iter().collect::<String>());
            }
            if !trigrams.is_empty() {
                let hits = trigrams
                    .iter()
                    .filter(|g| norm_secret.contains(g.as_str()))
                    .count();
                if hits * 100 >= trigrams.len() * 45 {
                    return true;
                }
            }
        }
    }
    false
}
