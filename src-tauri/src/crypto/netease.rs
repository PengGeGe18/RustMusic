//! 网易云 weapi 参数加密：AES-128-CBC 两轮 + RSA 加密密钥（与 netease_crypto.leno 一致）。

use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use base64::Engine;
use num_bigint::BigUint;

const IV: &str = "0102030405060708";
const KEY_ONE: &str = "0CoJUm6Qyw8W8jud";
const KEY_TWO: &str = "xYz9Kq2LmN8pR4sT";
const PUB_EXP: u32 = 65537;
const MODULUS_HEX: &str = "e0b509f6259df8642dbc35662901477df22677ec152b5ff68ace615bb7b725152b3ab17a876aea8a5aa76d2e417629ec4ee341f56135fccf695280104e0312ecbda92557c93870114af6c9d05c4f7f0c3685b7a46bee255932575cce10b424d813cfe4875d3e82047b97ddef52741d546b8e289dc6935b3ece0462db0a22b8e7";

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

fn aes_once(text: &str, key: &[u8; 16]) -> String {
    let encryptor = Aes128CbcEnc::new(key.into(), IV.as_bytes().into());
    let msg = text.as_bytes();
    let msg_len = msg.len();
    let mut buf = vec![0u8; msg_len + 16];
    buf[..msg_len].copy_from_slice(msg);
    let ct = encryptor
        .encrypt_padded_mut::<Pkcs7>(&mut buf, msg_len)
        .map(|s| s.to_vec())
        .unwrap_or_default();
    base64::engine::general_purpose::STANDARD.encode(ct)
}

pub fn weapi_params(json: &str) -> String {
    let first = aes_once(json, KEY_ONE.as_bytes().try_into().unwrap());
    aes_once(&first, KEY_TWO.as_bytes().try_into().unwrap())
}

/// 字符串整体反转后当大整数做 RSA，输出 256 位十六进制
pub fn rsa_encrypt(key: &str) -> String {
    let reversed: String = key.chars().rev().collect();
    let m = BigUint::from_bytes_be(reversed.as_bytes());
    let e = BigUint::from(PUB_EXP);
    let n = BigUint::parse_bytes(MODULUS_HEX.as_bytes(), 16).unwrap();
    let c = m.modpow(&e, &n);
    let hex = format!("{:x}", c);
    format!("{:0>256}", hex)
}

fn url_safe_b64(s: &str) -> String {
    s.replace('+', "%2B").replace('/', "%2F").replace('=', "%3D")
}

pub fn weapi_body(json: &str) -> String {
    format!(
        "params={}&encSecKey={}",
        url_safe_b64(&weapi_params(json)),
        rsa_encrypt(KEY_TWO)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gold_vector() {
        assert_eq!(weapi_params(r#"{"a":1}"#), "YAwRl+G2bY1p+OPVaNP5X8s9Uhpi3XTuYj7MQLpJqic=");
        assert_eq!(
            rsa_encrypt(KEY_TWO),
            "140045a002b91307e676d6ffa2aeb6db1ebf4fb93efbb4b5bcb4130cbbf58f0492d8beae356e0797f638618aff2b6874c4cc55ccc3c150c63d7acb1f3219533599ff220fe2c0c8d2e0fc04e3d8b0a1734028169acee3d66f14eb41453b746236c6ed368f7de91ab749474d540f5744497849353f7dc2c05d4461fdb9b5de86d2"
        );
    }
}
