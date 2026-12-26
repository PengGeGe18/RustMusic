//! QQ 音乐设备指纹（QIMEI36）注册 + 加密原语（与 qq_crypto.leno 一致）。

use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use base64::Engine;
use md5::{Digest, Md5};
use num_bigint::BigUint;
use rand::Rng;

pub const SECRET: &str = "ZdJqM15EeO2zWc08";
pub const APP_KEY: &str = "0AND0HD6FE4HY80F";
pub const PROXY: &str = "https://api.tencentmusic.com/tme/trpc/proxy";
pub const PROXY_APPID: &str = "qimei_qq_android";
pub const PROXY_SIGN_SALT: &str = "qimei_qq_androidpzAuCmaFAaFaHrdakPjLIEqKrGnSOOvH";
pub const APP_VERSION: &str = "13.2.5.8";
pub const RAND_CHARS: &str = "adbcdef1234567890";
pub const MODULUS_HEX: &str = "c4231830a2eb5fc2827170641e79d80fec51bda9a22e4b4ab37d1f205a4ae44d928cda25879f66a3429051663312a127faf8a246bdaaf63918417e90d7c95b5908aa6a2d0f852e4a6770294a548ac1c2fe8f1f252fb826f4ac86ab9a00e7ce47d002a56e7c4b51eb889acc60ca6adbc9f72e81f4d31b1dd7464805264530ab1d";
const PUB_EXP: u32 = 65537;
pub const FALLBACK_Q36: &str = "6c9d3cd110abca9b16311cee10001e717614";

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

fn md5_hex(s: &str) -> String {
    let mut h = Md5::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}

fn rand_str(n: usize, chars: &str) -> String {
    let set: Vec<char> = chars.chars().collect();
    let mut rng = rand::thread_rng();
    (0..n)
        .map(|_| set[rng.gen_range(0..set.len())])
        .collect()
}

/// RSA PKCS#1 v1.5 加密（1024 位模数），返回 256 位十六进制
fn rsa_pkcs1(msg: &str) -> String {
    let m = msg.as_bytes();
    if 128 < 3 + m.len() + 8 {
        return String::new();
    }
    let pslen = 128 - 3 - m.len();
    if pslen < 8 {
        return String::new();
    }
    let mut em = Vec::with_capacity(128);
    em.push(0u8);
    em.push(2u8);
    let mut rng = rand::thread_rng();
    for _ in 0..pslen {
        em.push(rng.gen_range(1..=255u8));
    }
    em.push(0u8);
    em.extend_from_slice(m);
    let v = BigUint::from_bytes_be(&em);
    let e = BigUint::from(PUB_EXP);
    let n = BigUint::parse_bytes(MODULUS_HEX.as_bytes(), 16).unwrap();
    let c = v.modpow(&e, &n);
    format!("{:0>256}", format!("{:x}", c))
}

fn aes_b64(text: &str, key: &str) -> String {
    let kb = key.as_bytes();
    let key16: [u8; 16] = kb.try_into().unwrap_or([0u8; 16]);
    let enc = Aes128CbcEnc::new(&key16.into(), &key16.into());
    let msg = text.as_bytes();
    let msg_len = msg.len();
    let mut buf = vec![0u8; msg_len + 16];
    buf[..msg_len].copy_from_slice(msg);
    let ct = enc
        .encrypt_padded_mut::<Pkcs7>(&mut buf, msg_len)
        .map(|s| s.to_vec())
        .unwrap_or_default();
    base64::engine::general_purpose::STANDARD.encode(ct)
}

fn random_imei() -> String {
    let mut rng = rand::thread_rng();
    let mut head = String::new();
    for _ in 0..14 {
        head.push(char::from_digit(rng.gen_range(0..10), 10).unwrap());
    }
    let mut sum = 0i64;
    for (i, c) in head.chars().enumerate() {
        let d = c.to_digit(10).unwrap() as i64;
        if i % 2 == 0 {
            let t = d * 2;
            sum += t / 10 + t % 10;
        } else {
            sum += d;
        }
    }
    format!("{}{}", head, (sum * 9) % 10)
}

fn random_beacon() -> String {
    let stamp = "2026-10-01";
    let r1 = rand::thread_rng().gen_range(100000..=999999);
    let r2 = rand::thread_rng().gen_range(100000000..=999999999);
    let mut out = String::new();
    for i in 1..=40 {
        let special = matches!(i, 1 | 2 | 13 | 14 | 17 | 18 | 21 | 22 | 25 | 26 | 29 | 30 | 33 | 34 | 37 | 38);
        if special {
            out.push_str(&format!("k{}:{}{}.{}", i, stamp, r1, r2));
        } else if i == 3 {
            out.push_str("k3:0000000000000000");
        } else if i == 4 {
            out.push_str(&format!("k4:{}", rand_str(16, "123456789abcdef")));
        } else {
            out.push_str(&format!("k{}:{}", i, rand::thread_rng().gen_range(0..=9999)));
        }
        out.push(';');
    }
    out
}

fn payload_json() -> String {
    let android_id = hex::encode(rand_str(8, "0123456789abcdef").as_bytes());
    let reserved = r#"{"harmony":"0","oz":"UhYmelwouA+V2nPWbOvLTgN2/m8jwGB+yUB5v9tysQg=","oo":"Xecjt+9S1+f8Pz2VLSxgpw==","kelong":"0","uptimes":"2026-10-08 12:00:00","clone":"0","containe":"","multiUser":"0","bod":"Xiaomi","dv":"sagit","firstLevel":"","manufact":"Xiaomi","name":"MI 6","host":"se.infra","kernel":"Linux 5.4.0-54-generic"}"#;
    let mut out = String::from("{");
    out.push_str(&format!("\"androidId\":\"{}\",", android_id));
    out.push_str("\"platformId\":1,");
    out.push_str(&format!("\"appKey\":\"{}\",", APP_KEY));
    out.push_str(&format!("\"appVersion\":\"{}\",", APP_VERSION));
    out.push_str(&format!("\"beaconIdSrc\":\"{}\",", random_beacon()));
    out.push_str("\"brand\":\"Xiaomi\",\"channelId\":\"10003505\",\"cid\":\"\",");
    out.push_str(&format!("\"imei\":\"{}\",", random_imei()));
    out.push_str("\"imsi\":\"\",\"mac\":\"\",\"model\":\"MI 6\",\"networkType\":\"unknown\",\"oaid\":\"\",");
    out.push_str("\"osVersion\":\"Android 10,level 29\",\"qimei\":\"\",\"qimei36\":\"\",");
    out.push_str("\"sdkVersion\":\"1.2.13.6\",\"targetSdkVersion\":\"33\",\"audit\":\"\",\"userId\":\"{}\",");
    out.push_str("\"packageId\":\"com.tencent.qqmusic\",\"deviceType\":\"Phone\",\"sdkName\":\"\",");
    out.push_str(&format!("\"reserved\":{}", serde_json::to_string(reserved).unwrap_or_else(|_| "\"\"".into())));
    out.push('}');
    out
}

/// 返回 QIMEI36；失败返回空串（调用方回落 FALLBACK_Q36）
pub async fn register_qimei() -> String {
    let cryptkey = rand_str(16, RAND_CHARS);
    let nonce = rand_str(16, RAND_CHARS);
    let ts = chrono::Utc::now().timestamp();
    let rsah = rsa_pkcs1(&cryptkey);
    if rsah.is_empty() {
        return String::new();
    }
    let rsah_bytes = hex::decode(&rsah).unwrap_or_default();
    let key = base64::engine::general_purpose::STANDARD.encode(&rsah_bytes);
    let params = aes_b64(&payload_json(), &cryptkey);
    let extra = format!("{{\"appKey\":\"{}\"}}", APP_KEY);
    let sign = md5_hex(&format!("{}{}{}{}{}{}", key, params, ts * 1000, nonce, SECRET, extra));
    let hsign = md5_hex(&format!("{}{}{}", PROXY_APPID, PROXY_SIGN_SALT, ts));
    let extra_encoded = serde_json::to_string(&extra).unwrap_or_else(|_| "\"\"".into());
    let body = format!(
        "{{\"app\":0,\"os\":1,\"qimeiParams\":{{\"key\":\"{}\",\"params\":\"{}\",\"time\":\"{}\",\"nonce\":\"{}\",\"sign\":\"{}\",\"extra\":{}}}}}",
        key, params, ts, nonce, sign, extra_encoded
    );
    let client = crate::http::client(20);
    let resp = client
        .post(PROXY)
        .header("Host", "api.tencentmusic.com")
        .header("method", "GetQimei")
        .header("service", "trpc.tme_datasvr.qimeiproxy.QimeiProxy")
        .header("appid", PROXY_APPID)
        .header("sign", hsign)
        .header("user-agent", "QQMusic")
        .header("timestamp", ts.to_string())
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await;
    let resp = match resp {
        Ok(r) => r,
        Err(_) => return String::new(),
    };
    if !resp.status().is_success() {
        return String::new();
    }
    let text = resp.text().await.unwrap_or_default();
    let root: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let inner = root.get("data").and_then(|v| v.as_str()).unwrap_or("");
    if inner.is_empty() {
        return String::new();
    }
    let mid: serde_json::Value = match serde_json::from_str(inner) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    mid.get("data")
        .and_then(|d| d.get("q36"))
        .or_else(|| mid.get("q36"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}
