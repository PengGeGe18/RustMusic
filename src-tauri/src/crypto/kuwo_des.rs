//! 酷我官方接口的 DES 变体（小端位序），与 kuwo_des.leno 逐位一致。

use base64::Engine;

const MASK32: u64 = 0xFFFF_FFFF;
const MASK64: u64 = 0xFFFF_FFFF_FFFF_FFFF;
const SECRET_KEY_SONG: &str = "ylzsxkwm";

const ROTLS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
const ROTMASK: [u64; 3] = [0, 0x10_0001, 0x30_0003];

const E: [i32; 64] = [
    31, 0, 1, 2, 3, 4, -1, -1, 3, 4, 5, 6, 7, 8, -1, -1, 7, 8, 9, 10, 11, 12, -1, -1, 11, 12, 13,
    14, 15, 16, -1, -1, 15, 16, 17, 18, 19, 20, -1, -1, 19, 20, 21, 22, 23, 24, -1, -1, 23, 24,
    25, 26, 27, 28, -1, -1, 27, 28, 29, 30, 31, 30, -1, -1,
];

const IP1: [i32; 64] = [
    39, 7, 47, 15, 55, 23, 63, 31, 38, 6, 46, 14, 54, 22, 62, 30, 37, 5, 45, 13, 53, 21, 61, 29,
    36, 4, 44, 12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27, 34, 2, 42, 10, 50, 18, 58, 26,
    33, 1, 41, 9, 49, 17, 57, 25, 32, 0, 40, 8, 48, 16, 56, 24,
];

const IP2: [i32; 64] = [
    57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61, 53, 45, 37, 29, 21, 13, 5, 63,
    55, 47, 39, 31, 23, 15, 7, 56, 48, 40, 32, 24, 16, 8, 0, 58, 50, 42, 34, 26, 18, 10, 2, 60, 52,
    44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6,
];

const PBOX: [i32; 32] = [
    15, 6, 19, 20, 28, 11, 27, 16, 0, 14, 22, 25, 4, 17, 30, 9, 1, 7, 23, 13, 31, 26, 2, 8, 18, 12,
    29, 5, 21, 10, 3, 24,
];

const PC1: [i32; 56] = [
    56, 48, 40, 32, 24, 16, 8, 0, 57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59,
    51, 43, 35, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 60, 52, 44, 36, 28,
    20, 12, 4, 27, 19, 11, 3,
];

const PC2: [i32; 64] = [
    13, 16, 10, 23, 0, 4, -1, -1, 2, 27, 14, 5, 20, 9, -1, -1, 22, 18, 11, 3, 25, 7, -1, -1, 15, 6,
    26, 19, 12, 1, -1, -1, 40, 51, 30, 36, 46, 54, -1, -1, 29, 39, 50, 44, 32, 47, -1, -1, 43, 48,
    38, 55, 33, 52, -1, -1, 45, 41, 49, 35, 28, 31, -1, -1,
];

const SBOX: [[u8; 64]; 8] = [
    [14,4,3,15,2,13,5,3,13,14,6,9,11,2,0,5,4,1,10,12,15,6,9,10,1,8,12,7,8,11,7,0,0,15,10,5,14,4,9,10,7,8,12,3,13,1,3,6,15,12,6,11,2,9,5,0,4,2,11,14,1,7,8,13],
    [15,0,9,5,6,10,12,9,8,7,2,12,3,13,5,2,1,14,7,8,11,4,0,3,14,11,13,6,4,1,10,15,3,13,12,11,15,3,6,0,4,10,1,7,8,4,11,14,13,8,0,6,2,15,9,5,7,1,10,12,14,2,5,9],
    [10,13,1,11,6,8,11,5,9,4,12,2,15,3,2,14,0,6,13,1,3,15,4,10,14,9,7,12,5,0,8,7,13,1,2,4,3,6,12,11,0,13,5,14,6,8,15,2,7,10,8,15,4,9,11,5,9,0,14,3,10,7,1,12],
    [7,10,1,15,0,12,11,5,14,9,8,3,9,7,4,8,13,6,2,1,6,11,12,2,3,0,5,14,10,13,15,4,13,3,4,9,6,10,1,12,11,0,2,5,0,13,14,2,8,15,7,4,15,1,10,7,5,6,12,11,3,8,9,14],
    [2,4,8,15,7,10,13,6,4,1,3,12,11,7,14,0,12,2,5,9,10,13,0,3,1,11,15,5,6,8,9,14,14,11,5,6,4,1,3,10,2,12,15,0,13,2,8,5,11,8,0,15,7,14,9,4,12,7,10,9,1,13,6,3],
    [12,9,0,7,9,2,14,1,10,15,3,4,6,12,5,11,1,14,13,0,2,8,7,13,15,5,4,10,8,3,11,6,10,4,6,11,7,9,0,6,4,2,13,1,9,15,3,8,15,3,1,14,12,5,11,0,2,12,14,7,5,10,8,13],
    [4,1,3,10,15,12,5,0,2,11,9,6,8,7,6,9,11,4,12,15,0,3,10,5,14,13,7,8,13,14,1,2,13,6,14,9,4,1,2,14,11,13,5,0,1,10,8,3,0,11,3,5,9,4,15,2,7,8,12,15,10,7,6,12],
    [13,7,10,0,6,9,5,15,8,4,3,10,11,14,12,5,2,11,9,6,15,12,0,3,4,1,14,13,1,2,7,8,1,2,12,15,10,4,0,3,13,14,6,9,7,8,9,6,15,1,5,12,3,10,14,5,8,7,11,0,4,13,2,11],
];

fn shuffle(table: &[i32], bits: usize, value: u64) -> u64 {
    let mut out: u64 = 0;
    for p in 0..bits.min(table.len()) {
        let src = table[p];
        if src >= 0 && ((value >> (src as u32)) & 1) != 0 {
            out |= 1u64 << p;
        }
    }
    out & MASK64
}

fn make_subkeys(keyint: u64, mode: i32) -> [u64; 16] {
    let mut keys = [0u64; 16];
    let mut cv = shuffle(&PC1, 56, keyint);
    for i in 0..16 {
        let amt = ROTLS[i] as u32;
        let mask = ROTMASK[amt as usize];
        cv = (((cv & mask) << (28 - amt)) | ((cv & (MASK64 - mask)) >> amt)) & MASK64;
        keys[i] = shuffle(&PC2, 64, cv);
    }
    if mode == 1 {
        keys.reverse();
    }
    keys
}

fn des64(keys: &[u64; 16], block: u64) -> u64 {
    let permuted = shuffle(&IP2, 64, block);
    let mut halves = [permuted & MASK32, (permuted >> 32) & MASK32];
    for &key in keys.iter() {
        let mixed = shuffle(&E, 64, halves[1]) ^ key;
        let mut bits: u64 = 0;
        for b in (0..8).rev() {
            let idx = ((mixed >> (b * 8)) & 0xFF) as usize;
            bits = (bits << 4) | (SBOX[b][idx.min(63)] as u64 & 15);
        }
        halves = [halves[1], (halves[0] ^ shuffle(&PBOX, 32, bits)) & MASK32];
    }
    let pre = ((halves[0] & MASK32) << 32) | (halves[1] & MASK32);
    shuffle(&IP1, 64, pre) & MASK64
}

fn key_from_string(key: &str) -> u64 {
    let mut value: u64 = 0;
    for (i, &b) in key.as_bytes().iter().enumerate().take(8) {
        value |= (b as u64) << (i * 8);
    }
    value & MASK64
}

pub fn crypt_bytes(msg: &[u8], mode: i32) -> Vec<u8> {
    let keys = make_subkeys(key_from_string(SECRET_KEY_SONG), mode);
    let mut out = Vec::new();
    let fullblocks = msg.len() / 8;
    for m in 0..fullblocks {
        let mut block: u64 = 0;
        for i in 0..8 {
            block |= ((msg[m * 8 + i] as u64) & 0xFF) << (i * 8);
        }
        let v = des64(&keys, block & MASK64);
        for k in 0..8 {
            out.push(((v >> (k * 8)) & 0xFF) as u8);
        }
    }
    if msg.len() % 8 != 0 || mode == 0 {
        let mut tail: u64 = 0;
        for i in 0..(msg.len() % 8) {
            tail |= ((msg[fullblocks * 8 + i] as u64) & 0xFF) << (i * 8);
        }
        let v = des64(&keys, tail & MASK64);
        for k in 0..8 {
            out.push(((v >> (k * 8)) & 0xFF) as u8);
        }
    }
    out
}

pub fn encrypt_query(query: &str) -> String {
    let raw = crypt_bytes(query.as_bytes(), 0);
    base64::engine::general_purpose::STANDARD.encode(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gold_vectors() {
        assert_eq!(encrypt_query("A"), "lRB6F4cFq24=");
        assert_eq!(encrypt_query("ABCDEFG"), "c728gu5BkTk=");
        assert_eq!(encrypt_query("ABCDEFGH"), "oPA67H8m9vRqY0iIU+Qd0Q==");
        assert_eq!(encrypt_query("ABCDEFGHI"), "oPA67H8m9vSBuxSWuOFBNQ==");
    }
}
