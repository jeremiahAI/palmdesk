use base64::{Engine, engine::general_purpose::STANDARD};
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sill_core::{
    host_info::{HostInfo, SignedHostInfo},
    payloads::*,
    wire::{HEADER_LEN, Message, kind},
};
use std::{fs, path::Path};

fn unhex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    assert_eq!(s.len() % 2, 0);
    assert!(
        s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
        "hex must be lowercase"
    );
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn roundtrip<T: DeserializeOwned + Serialize>(v: &Value) {
    let typed: T = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(serde_json::to_value(typed).unwrap(), *v);
}
fn signed_info(v: &Value) {
    roundtrip::<SignedHostInfo>(v);
    let signed: SignedHostInfo = serde_json::from_value(v.clone()).unwrap();
    let raw = STANDARD.decode(&signed.info).unwrap();
    let inner: Value = serde_json::from_slice(&raw).unwrap();
    roundtrip::<HostInfo>(&inner);
    assert_eq!(inner["os"], "windows");
    let key = VerifyingKey::from_sec1_bytes(&STANDARD.decode(&signed.key).unwrap()).unwrap();
    let signature = Signature::from_der(&STANDARD.decode(&signed.sig).unwrap()).unwrap();
    key.verify(&raw, &signature).unwrap();
    // Host signs canonical Value bytes; parsing and reserializing also verifies.
    key.verify(&serde_json::to_vec(&inner).unwrap(), &signature)
        .unwrap();
    use p256::pkcs8::EncodePublicKey;
    use sha2::{Digest, Sha256};
    let fp: [u8; 32] = Sha256::digest(key.to_public_key_der().unwrap().as_bytes()).into();
    assert_eq!(inner["macID"], sill_core::identity::mac_id(&fp));
}
#[tokio::test]
async fn every_wire_fixture() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/wire");
    let mut pairs = 0;
    let mut paths: Vec<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    paths.sort();
    for path in paths {
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            assert!(
                path.with_extension("hex").exists(),
                "missing hex for {path:?}"
            );
        }
        if path.extension().and_then(|e| e.to_str()) != Some("hex") {
            continue;
        }
        let meta: Value =
            serde_json::from_slice(&fs::read(path.with_extension("json")).unwrap()).unwrap();
        assert!(
            meta["note"]
                .as_str()
                .is_some_and(|n| !n.is_empty() && !n.contains('\n'))
        );
        let bytes = unhex(&fs::read_to_string(&path).unwrap());
        let mut remaining = bytes.as_slice();
        let decoded = Message::read(&mut remaining, 32 << 20).await.unwrap();
        assert!(remaining.is_empty(), "trailing bytes in {path:?}");
        let expected = Message {
            video: None,
            kind: meta["kind"].as_u64().unwrap().try_into().unwrap(),
            timestamp: meta["timestamp"].as_f64().unwrap(),
            keyframe: meta["keyframe"].as_bool().unwrap(),
            payload: decoded.payload.clone(),
        };
        assert_eq!(
            &bytes[..HEADER_LEN],
            &expected.header().unwrap(),
            "header {path:?}"
        );
        assert_eq!(expected.timestamp, 1765300000.5);
        if decoded.kind == kind::CURSOR_SHAPE {
            assert!(meta.get("payload").is_none());
            let cursor = CursorShape::decode(&decoded.payload).unwrap();
            let binary = &meta["binary"];
            assert_eq!(
                json!([cursor.hot_x, cursor.hot_y, cursor.width, cursor.height]),
                json!([
                    binary["hotX"],
                    binary["hotY"],
                    binary["width"],
                    binary["height"]
                ])
            );
            assert_eq!(cursor.png, unhex(binary["png"].as_str().unwrap()));
            assert_eq!(cursor.encode().unwrap(), decoded.payload);
        } else {
            assert!(meta.get("binary").is_none());
            let payload: Value = serde_json::from_slice(&decoded.payload).unwrap();
            assert_eq!(payload, meta["payload"], "payload {path:?}");
            match decoded.kind {
                kind::HELLO => {
                    roundtrip::<Hello>(&payload);
                    let hello: Hello = serde_json::from_value(payload.clone()).unwrap();
                    assert_eq!(
                        hello.key_mode(),
                        if payload.get("keys").and_then(Value::as_str) == Some("exact") {
                            KeyMode::Exact
                        } else {
                            KeyMode::Alias
                        }
                    );
                }
                kind::HOST_SETTINGS => roundtrip::<HostSettings>(&payload),
                kind::MAC_INFO => signed_info(&payload),
                kind::TEXT_FOCUS => roundtrip::<TextFocus>(&payload),
                kind::INPUT => roundtrip::<InputEvent>(&payload),
                kind::SYSTEM_PROMPT => {
                    roundtrip::<SystemPrompt>(&payload);
                    let prompt: SystemPrompt = serde_json::from_value(payload.clone()).unwrap();
                    assert_eq!(
                        prompt.known_kind().is_some(),
                        prompt.up && prompt.kind.is_some()
                    );
                    assert_eq!(prompt.known_result().is_some(), prompt.result.is_some());
                }
                kind::PROMPT_ACTION => roundtrip::<PromptAction>(&payload),
                kind::SECRET_TEXT => {
                    roundtrip::<SecretText>(&payload);
                    let secret: SecretText = serde_json::from_value(payload.clone()).unwrap();
                    assert_eq!(secret.presses_return(), payload.get("enter").is_none());
                    assert_eq!(
                        secret.prompt.as_deref(),
                        payload.get("prompt").and_then(|p| p.as_str())
                    );
                }
                other => panic!("add typed validation for fixture kind {other}: {path:?}"),
            }
        }
        pairs += 1;
    }
    assert!(pairs > 0, "empty fixture corpus");
    println!("validated {pairs} golden wire pairs");
}
#[test]
fn system_prompt_kinds() {
    let prompt = |v: Value| serde_json::from_value::<SystemPrompt>(v).unwrap();
    let field =
        prompt(json!({"up":true,"kind":"field","app":"Safari","site":"accounts.google.com"}));
    assert_eq!(field.known_kind(), Some(PromptKind::Field));
    assert_eq!(field.site.as_deref(), Some("accounts.google.com"));
    assert!(field.takes_password() && !field.saves_password());
    assert!(prompt(json!({"up":true,"kind":"password","lockScreen":true})).saves_password());
    assert!(!prompt(json!({"up":true,"kind":"password"})).saves_password());
    assert!(!prompt(json!({"up":true,"kind":"touchID"})).takes_password());
    assert!(!prompt(json!({"up":true,"kind":"passkey"})).takes_password());
    assert_eq!(
        prompt(json!({"up":true,"kind":"password","lockScreen":true})).lock_screen,
        Some(true)
    );
    assert_eq!(
        serde_json::to_value(PromptAction {
            action: Some("usePassword".into())
        })
        .unwrap(),
        json!({"action":"usePassword"})
    );
    assert_eq!(
        prompt(json!({"up":true,"kind":"touchID"})).known_kind(),
        Some(PromptKind::TouchId)
    );
    assert_eq!(
        prompt(json!({"up":true,"kind":"faceID"})).known_kind(),
        Some(PromptKind::Other)
    );
    assert_eq!(
        prompt(json!({"up":false,"kind":"password"})).known_kind(),
        None
    );
    assert_eq!(
        prompt(json!({"up":false,"result":"tooSoon"})).known_result(),
        Some(PromptResult::TooSoon)
    );
    assert_eq!(
        serde_json::to_value(SecretText::new("x".into(), true)).unwrap(),
        json!({"text":"x"})
    );
    assert_eq!(
        serde_json::to_value(SecretText::new("x".into(), false)).unwrap(),
        json!({"text":"x","enter":false})
    );
    let hello: Hello = serde_json::from_value(json!({"secrets":1})).unwrap();
    assert_eq!(hello.secrets, Some(1));
}

#[test]
fn password_acceptance() {
    let prompt = |v: Value| serde_json::from_value::<SystemPrompt>(v).unwrap();
    use std::time::Duration;
    let original = prompt(json!({"up":true,"kind":"password","display":1}));
    let moved = prompt(json!({"up":true,"kind":"password","display":2}));
    let field = prompt(json!({"up":true,"kind":"field"}));
    let within = Duration::from_secs(6);
    assert!(!original.accepted(None, false, within));
    assert!(!original.accepted(Some(&moved), true, within));
    assert!(original.accepted(None, true, within));
    assert!(original.accepted(Some(&field), true, within));
    assert!(!original.accepted(None, true, within + Duration::from_millis(1)));
}
