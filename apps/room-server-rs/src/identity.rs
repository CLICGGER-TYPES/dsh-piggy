//! M4 soft identity：join 顶层的可选 `identity` 字段。
//!
//! 只做格式归一化与 soft 审核，不改变 profile 兼容，也不提供签名证明。
//! `v=1` 是当前唯一支持的版本；缺失 identity 视为老客户端。

use serde_json::{Map, Value};

use crate::moderation::{
    normalize_install_id, normalize_machine_code, normalize_pig_id, normalize_player_key,
    JoinIdentity,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    Invalid,
}

/// `identity` 缺失 → 老客户端（空身份）。
/// `identity` 存在 → 必须是 v=1 的完整 soft 身份，未知字段/非法值一律拒绝。
pub fn parse_identity(value: Option<&Value>) -> Result<JoinIdentity, IdentityError> {
    let Some(value) = value else {
        return Ok(JoinIdentity::default());
    };
    let Some(map) = value.as_object() else {
        return Err(IdentityError::Invalid);
    };
    if !allowed_keys(
        map,
        &["v", "installId", "machineCode", "pigId", "playerKey"],
    ) {
        return Err(IdentityError::Invalid);
    }
    let Some(version) = map.get("v").and_then(Value::as_u64) else {
        return Err(IdentityError::Invalid);
    };
    if version != 1 {
        return Err(IdentityError::Invalid);
    }
    let install_id = map
        .get("installId")
        .and_then(Value::as_str)
        .and_then(|raw| normalize_install_id(raw).ok())
        .filter(|value| (8..=80).contains(&value.len()))
        .ok_or(IdentityError::Invalid)?;
    let machine_code = map
        .get("machineCode")
        .and_then(Value::as_str)
        .and_then(|raw| normalize_machine_code(raw).ok())
        .ok_or(IdentityError::Invalid)?;
    let pig_id = optional_string(map.get("pigId"))
        .map(|raw| normalize_pig_id(&raw))
        .transpose()
        .map_err(|_| IdentityError::Invalid)?
        .filter(|value| !value.is_empty());
    let player_key = optional_string(map.get("playerKey"))
        .map(|raw| normalize_player_key(&raw))
        .transpose()
        .map_err(|_| IdentityError::Invalid)?
        .filter(|value| !value.is_empty());
    Ok(JoinIdentity {
        player_key,
        machine_code: Some(machine_code),
        pig_id,
        install_id: Some(install_id),
    })
}

fn allowed_keys(map: &Map<String, Value>, allowed: &[&str]) -> bool {
    map.keys().all(|key| allowed.contains(&key.as_str()))
}

fn optional_string(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(_) => Some(String::new()),
    }
}

/// join 审计/管理面需要的身份字段；不包含 profile/token。
pub fn identity_fields(identity: &JoinIdentity) -> Value {
    serde_json::json!({
        "playerKey": identity.player_key,
        "machineCode": identity.machine_code,
        "pigId": identity.pig_id,
        "installId": identity.install_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid() -> Value {
        json!({
            "v": 1,
            "installId": "0b8f6f2e-4f61-4c4f-9d8e-3a3a7f6c1d21",
            "machineCode": "mc-7f3a-9c21-abcd",
            "pigId": "PIG-ABC",
        })
    }

    #[test]
    fn missing_identity_is_old_client() {
        let identity = parse_identity(None).expect("old client");
        assert_eq!(identity, JoinIdentity::default());
    }

    #[test]
    fn valid_soft_identity_is_normalized() {
        let identity = parse_identity(Some(&valid())).expect("identity");
        assert_eq!(
            identity.install_id.as_deref(),
            Some("0b8f6f2e-4f61-4c4f-9d8e-3a3a7f6c1d21")
        );
        assert_eq!(identity.machine_code.as_deref(), Some("MC-7F3A-9C21-ABCD"));
        assert_eq!(identity.pig_id.as_deref(), Some("pig-abc"));
    }

    #[test]
    fn unknown_fields_and_versions_are_rejected() {
        let mut extra = valid();
        extra["proof"] = json!("x");
        assert_eq!(parse_identity(Some(&extra)), Err(IdentityError::Invalid));

        let mut version = valid();
        version["v"] = json!(2);
        assert_eq!(parse_identity(Some(&version)), Err(IdentityError::Invalid));
    }

    #[test]
    fn missing_required_fields_are_rejected() {
        let mut value = valid();
        value.as_object_mut().unwrap().remove("machineCode");
        assert_eq!(parse_identity(Some(&value)), Err(IdentityError::Invalid));
        assert_eq!(
            parse_identity(Some(&json!(null))),
            Err(IdentityError::Invalid)
        );
        assert_eq!(
            parse_identity(Some(
                &json!({"v": 1, "installId": "short", "machineCode": "MC-1"})
            )),
            Err(IdentityError::Invalid)
        );
    }

    #[test]
    fn optional_player_key_is_kept() {
        let mut value = valid();
        value["playerKey"] = json!("ed25519:AbCdEf");
        let identity = parse_identity(Some(&value)).expect("identity");
        assert_eq!(identity.player_key.as_deref(), Some("ed25519:AbCdEf"));
    }
}
