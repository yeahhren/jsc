use super::{Data, Fault, OpResult};

fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}

fn bad(code: &str, msg: impl Into<String>) -> Fault {
    Fault::new(code, msg.into())
}

pub fn aes(a: &[Data]) -> OpResult {
    use aes::{Aes128, Aes192, Aes256};
    use aes_gcm::aead::{generic_array::GenericArray, Aead, KeyInit, Payload};
    use cbc::cipher::{block_padding::{NoPadding, Pkcs7}, BlockDecryptMut, BlockEncryptMut, KeyIvInit, StreamCipher};
    let mode = arg(a, 0).str()?.to_string();
    let key = arg(a, 1).bytes()?;
    let iv = arg(a, 2).bytes()?;
    let mut data = arg(a, 3).bytes()?;
    let encrypt = arg(a, 4).bool();
    let aad = arg(a, 5).bytes().unwrap_or_default();
    let pad = !matches!(arg(a, 6), Data::Bool(false));
    let klen = key.len();
    if !matches!(klen, 16 | 24 | 32) {
        return Err(bad("ERR_CRYPTO_INVALID_KEYLEN", "Invalid key length"));
    }
    let ivfail = || bad("ERR_CRYPTO_INVALID_IV", "Invalid initialization vector");
    match mode.as_str() {
        "cbc" => {
            if iv.len() != 16 {
                return Err(ivfail());
            }
            macro_rules! cbc {
                ($aes:ty) => {{
                    if encrypt {
                        let c = cbc::Encryptor::<$aes>::new_from_slices(&key, &iv).map_err(|_| ivfail())?;
                        if pad {
                            c.encrypt_padded_vec_mut::<Pkcs7>(&data)
                        } else {
                            if data.len() % 16 != 0 {
                                return Err(bad("ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH", "wrong final block length"));
                            }
                            c.encrypt_padded_vec_mut::<NoPadding>(&data)
                        }
                    } else {
                        let c = cbc::Decryptor::<$aes>::new_from_slices(&key, &iv).map_err(|_| ivfail())?;
                        let r = if pad { c.decrypt_padded_vec_mut::<Pkcs7>(&data).ok() } else { c.decrypt_padded_vec_mut::<NoPadding>(&data).ok() };
                        r.ok_or_else(|| bad("ERR_OSSL_BAD_DECRYPT", "error:1C800064:Provider routines::bad decrypt"))?
                    }
                }};
            }
            Ok(Data::Bytes(match klen {
                16 => cbc!(Aes128),
                24 => cbc!(Aes192),
                _ => cbc!(Aes256),
            }))
        }
        "ctr" => {
            if iv.len() != 16 {
                return Err(ivfail());
            }
            macro_rules! ctr {
                ($aes:ty) => {{
                    let mut c = ctr::Ctr128BE::<$aes>::new_from_slices(&key, &iv).map_err(|_| ivfail())?;
                    c.apply_keystream(&mut data);
                }};
            }
            match klen {
                16 => ctr!(Aes128),
                24 => ctr!(Aes192),
                _ => ctr!(Aes256),
            }
            Ok(Data::Bytes(data))
        }
        "gcm" => {
            macro_rules! gcm {
                ($aes:ty, $n:ty) => {{
                    let c = aes_gcm::AesGcm::<$aes, $n>::new_from_slice(&key).map_err(|_| bad("ERR_CRYPTO_INVALID_KEYLEN", "Invalid key length"))?;
                    let nonce = GenericArray::from_slice(&iv);
                    let p = Payload { msg: &data, aad: &aad };
                    if encrypt {
                        c.encrypt(nonce, p).map_err(|_| bad("ERR_CRYPTO", "encryption failed"))?
                    } else {
                        c.decrypt(nonce, p).map_err(|_| bad("ERR_OSSL_BAD_DECRYPT", "Unsupported state or unable to authenticate data"))?
                    }
                }};
            }
            use aes_gcm::aead::consts::{U12, U16};
            let out = match (klen, iv.len()) {
                (16, 12) => gcm!(Aes128, U12),
                (24, 12) => gcm!(Aes192, U12),
                (32, 12) => gcm!(Aes256, U12),
                (16, 16) => gcm!(Aes128, U16),
                (24, 16) => gcm!(Aes192, U16),
                (32, 16) => gcm!(Aes256, U16),
                _ => return Err(ivfail()),
            };
            Ok(Data::Bytes(out))
        }
        other => Err(bad("ERR_CRYPTO_UNKNOWN_CIPHER", format!("Unknown cipher mode: {other}"))),
    }
}

fn random32() -> Result<[u8; 32], Fault> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| bad("ERR_CRYPTO", e.to_string()))?;
    Ok(b)
}

fn random48() -> Result<[u8; 48], Fault> {
    let mut b = [0u8; 48];
    getrandom::fill(&mut b).map_err(|e| bad("ERR_CRYPTO", e.to_string()))?;
    Ok(b)
}

fn invalid(what: &str) -> Fault {
    bad("ERR_CRYPTO_INVALID_KEY", format!("Invalid {what}"))
}

pub fn ec(a: &[Data]) -> OpResult {
    let op = arg(a, 0).str()?.to_string();
    let curve = arg(a, 1).str()?.to_string();
    macro_rules! curve {
        ($c:ident, $rand:ident) => {{
            use $c::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
            use $c::ecdsa::{Signature, SigningKey, VerifyingKey};
            use $c::elliptic_curve::sec1::ToEncodedPoint;
            use $c::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
            use $c::{PublicKey, SecretKey};
            let pub_of = |sk: &SecretKey| sk.public_key().to_encoded_point(false).as_bytes().to_vec();
            match op.as_str() {
                "gen" => loop {
                    let r = $rand()?;
                    if let Ok(sk) = SecretKey::from_slice(&r) {
                        break Ok(Data::List(vec![Data::Bytes(sk.to_bytes().to_vec()), Data::Bytes(pub_of(&sk))]));
                    }
                },
                "pub" => {
                    let sk = SecretKey::from_slice(&arg(a, 2).bytes()?).map_err(|_| invalid("private key"))?;
                    Ok(Data::Bytes(pub_of(&sk)))
                }
                "check" => Ok(Data::Bool(PublicKey::from_sec1_bytes(&arg(a, 2).bytes()?).is_ok())),
                "sign" => {
                    let sk = SigningKey::from_slice(&arg(a, 2).bytes()?).map_err(|_| invalid("private key"))?;
                    let sig: Signature = sk.sign_prehash(&arg(a, 3).bytes()?).map_err(|e| bad("ERR_CRYPTO", e.to_string()))?;
                    Ok(Data::Bytes(sig.to_bytes().to_vec()))
                }
                "verify" => {
                    let Ok(vk) = VerifyingKey::from_sec1_bytes(&arg(a, 2).bytes()?) else { return Ok(Data::Bool(false)) };
                    let Ok(sig) = Signature::from_slice(&arg(a, 4).bytes()?) else { return Ok(Data::Bool(false)) };
                    Ok(Data::Bool(vk.verify_prehash(&arg(a, 3).bytes()?, &sig).is_ok()))
                }
                "ecdh" => {
                    let sk = SecretKey::from_slice(&arg(a, 2).bytes()?).map_err(|_| invalid("private key"))?;
                    let pk = PublicKey::from_sec1_bytes(&arg(a, 3).bytes()?).map_err(|_| invalid("public key"))?;
                    let s = $c::ecdh::diffie_hellman(sk.to_nonzero_scalar(), pk.as_affine());
                    Ok(Data::Bytes(s.raw_secret_bytes().to_vec()))
                }
                "pkcs8" => {
                    let sk = SecretKey::from_slice(&arg(a, 2).bytes()?).map_err(|_| invalid("private key"))?;
                    Ok(Data::Bytes(sk.to_pkcs8_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec()))
                }
                "spki" => {
                    let pk = PublicKey::from_sec1_bytes(&arg(a, 2).bytes()?).map_err(|_| invalid("public key"))?;
                    Ok(Data::Bytes(pk.to_public_key_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec()))
                }
                "fromPkcs8" => {
                    let sk = SecretKey::from_pkcs8_der(&arg(a, 2).bytes()?).map_err(|_| invalid("PKCS#8 key"))?;
                    Ok(Data::List(vec![Data::Bytes(sk.to_bytes().to_vec()), Data::Bytes(pub_of(&sk))]))
                }
                "fromSpki" => {
                    let pk = PublicKey::from_public_key_der(&arg(a, 2).bytes()?).map_err(|_| invalid("SPKI key"))?;
                    Ok(Data::Bytes(pk.to_encoded_point(false).as_bytes().to_vec()))
                }
                other => Err(bad("ERR_CRYPTO", format!("unknown ec op {other}"))),
            }
        }};
    }
    match curve.as_str() {
        "P-256" => curve!(p256, random32),
        "P-384" => curve!(p384, random48),
        other => Err(bad("ERR_CRYPTO_UNKNOWN_CURVE", format!("Unsupported curve: {other}"))),
    }
}

pub fn ed25519(a: &[Data]) -> OpResult {
    use ed25519_dalek::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
    use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
    let op = arg(a, 0).str()?.to_string();
    let seed = |i: usize| -> Result<SigningKey, Fault> {
        let b: [u8; 32] = arg(a, i).bytes()?.try_into().map_err(|_| invalid("Ed25519 private key"))?;
        Ok(SigningKey::from_bytes(&b))
    };
    let public = |i: usize| -> Result<VerifyingKey, Fault> {
        let b: [u8; 32] = arg(a, i).bytes()?.try_into().map_err(|_| invalid("Ed25519 public key"))?;
        VerifyingKey::from_bytes(&b).map_err(|_| invalid("Ed25519 public key"))
    };
    match op.as_str() {
        "gen" => {
            let sk = SigningKey::from_bytes(&random32()?);
            Ok(Data::List(vec![Data::Bytes(sk.to_bytes().to_vec()), Data::Bytes(sk.verifying_key().to_bytes().to_vec())]))
        }
        "pub" => Ok(Data::Bytes(seed(1)?.verifying_key().to_bytes().to_vec())),
        "sign" => Ok(Data::Bytes(seed(1)?.sign(&arg(a, 2).bytes()?).to_bytes().to_vec())),
        "verify" => {
            let Ok(vk) = public(1) else { return Ok(Data::Bool(false)) };
            let Ok(sig) = Signature::from_slice(&arg(a, 3).bytes()?) else { return Ok(Data::Bool(false)) };
            Ok(Data::Bool(vk.verify(&arg(a, 2).bytes()?, &sig).is_ok()))
        }
        "pkcs8" => Ok(Data::Bytes(seed(1)?.to_pkcs8_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec())),
        "spki" => Ok(Data::Bytes(public(1)?.to_public_key_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec())),
        "fromPkcs8" => {
            let sk = SigningKey::from_pkcs8_der(&arg(a, 1).bytes()?).map_err(|_| invalid("PKCS#8 key"))?;
            Ok(Data::List(vec![Data::Bytes(sk.to_bytes().to_vec()), Data::Bytes(sk.verifying_key().to_bytes().to_vec())]))
        }
        "fromSpki" => {
            let vk = VerifyingKey::from_public_key_der(&arg(a, 1).bytes()?).map_err(|_| invalid("SPKI key"))?;
            Ok(Data::Bytes(vk.to_bytes().to_vec()))
        }
        other => Err(bad("ERR_CRYPTO", format!("unknown ed25519 op {other}"))),
    }
}

pub fn rsa(a: &[Data]) -> OpResult {
    use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
    use rsa::signature::{RandomizedSigner, SignatureEncoding, Signer, Verifier};
    use rsa::traits::{PrivateKeyParts, PublicKeyParts};
    use rsa::{BigUint, Oaep, RsaPrivateKey, RsaPublicKey};
    let op = arg(a, 0).str()?.to_string();
    let priv_of = |i: usize| RsaPrivateKey::from_pkcs8_der(&arg(a, i).bytes()?).map_err(|_| invalid("RSA private key"));
    let pub_of = |i: usize| RsaPublicKey::from_public_key_der(&arg(a, i).bytes()?).map_err(|_| invalid("RSA public key"));
    let big = |i: usize| -> Result<BigUint, Fault> { Ok(BigUint::from_bytes_be(&arg(a, i).bytes()?)) };
    let be = |n: &BigUint| Data::Bytes(n.to_bytes_be());
    let fail = |e: rsa::Error| bad("ERR_OSSL_RSA", e.to_string());
    let hash = arg(a, 1).str().map(|s| s.to_string()).unwrap_or_default();
    macro_rules! with_hash {
        ($h:ident => $body:expr) => {
            match hash.as_str() {
                "sha1" => { type $h = sha1::Sha1; $body }
                "sha256" => { type $h = sha2::Sha256; $body }
                "sha384" => { type $h = sha2::Sha384; $body }
                "sha512" => { type $h = sha2::Sha512; $body }
                other => return Err(bad("ERR_CRYPTO_INVALID_DIGEST", format!("Invalid digest: {other}"))),
            }
        };
    }
    match op.as_str() {
        "gen" => {
            let bits = arg(a, 1).num()? as usize;
            let e = BigUint::from_bytes_be(&arg(a, 2).bytes()?);
            let mut rng = rsa::rand_core::OsRng;
            let k = RsaPrivateKey::new_with_exp(&mut rng, bits, &e).map_err(fail)?;
            Ok(Data::Bytes(k.to_pkcs8_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec()))
        }
        "spki" => {
            let k = RsaPublicKey::from(&priv_of(1)?);
            Ok(Data::Bytes(k.to_public_key_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec()))
        }
        "parts" => {
            let mut k = priv_of(1)?;
            k.precompute().map_err(fail)?;
            let p = k.primes();
            Ok(Data::List(vec![
                be(k.n()), be(k.e()), be(k.d()), be(&p[0]), be(&p[1]),
                be(k.dp().ok_or_else(|| invalid("RSA key"))?), be(k.dq().ok_or_else(|| invalid("RSA key"))?),
                Data::Bytes(k.qinv().ok_or_else(|| invalid("RSA key"))?.to_bytes_be().1),
            ]))
        }
        "fromParts" => {
            let k = RsaPrivateKey::from_components(big(1)?, big(2)?, big(3)?, vec![big(4)?, big(5)?]).map_err(fail)?;
            k.validate().map_err(fail)?;
            Ok(Data::Bytes(k.to_pkcs8_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec()))
        }
        "pubFromParts" => {
            let k = RsaPublicKey::new(big(1)?, big(2)?).map_err(fail)?;
            Ok(Data::Bytes(k.to_public_key_der().map_err(|e| bad("ERR_CRYPTO", e.to_string()))?.as_bytes().to_vec()))
        }
        "pubParts" => {
            let k = pub_of(1)?;
            Ok(Data::List(vec![be(k.n()), be(k.e())]))
        }
        "sign" => {
            let scheme = arg(a, 1).str()?.to_string();
            let hash = arg(a, 2).str()?.to_string();
            let k = priv_of(3)?;
            let data = arg(a, 4).bytes()?;
            let salt = arg(a, 5).num().unwrap_or(0.0) as usize;
            macro_rules! sign {
                ($h:ty) => {{
                    if scheme == "pss" {
                        let sk = rsa::pss::SigningKey::<$h>::new_with_salt_len(k, salt);
                        sk.sign_with_rng(&mut rsa::rand_core::OsRng, &data).to_vec()
                    } else {
                        rsa::pkcs1v15::SigningKey::<$h>::new(k).sign(&data).to_vec()
                    }
                }};
            }
            Ok(Data::Bytes(match hash.as_str() {
                "sha1" => sign!(sha1::Sha1),
                "sha256" => sign!(sha2::Sha256),
                "sha384" => sign!(sha2::Sha384),
                "sha512" => sign!(sha2::Sha512),
                other => return Err(bad("ERR_CRYPTO_INVALID_DIGEST", format!("Invalid digest: {other}"))),
            }))
        }
        "verify" => {
            let scheme = arg(a, 1).str()?.to_string();
            let hash = arg(a, 2).str()?.to_string();
            let Ok(k) = RsaPublicKey::from_public_key_der(&arg(a, 3).bytes()?) else { return Ok(Data::Bool(false)) };
            let data = arg(a, 4).bytes()?;
            let sig = arg(a, 5).bytes()?;
            let salt = arg(a, 6).num().unwrap_or(0.0) as usize;
            macro_rules! verify {
                ($h:ty) => {{
                    if scheme == "pss" {
                        match rsa::pss::Signature::try_from(sig.as_slice()) {
                            Ok(s) => rsa::pss::VerifyingKey::<$h>::new_with_salt_len(k, salt).verify(&data, &s).is_ok(),
                            Err(_) => false,
                        }
                    } else {
                        match rsa::pkcs1v15::Signature::try_from(sig.as_slice()) {
                            Ok(s) => rsa::pkcs1v15::VerifyingKey::<$h>::new(k).verify(&data, &s).is_ok(),
                            Err(_) => false,
                        }
                    }
                }};
            }
            Ok(Data::Bool(match hash.as_str() {
                "sha1" => verify!(sha1::Sha1),
                "sha256" => verify!(sha2::Sha256),
                "sha384" => verify!(sha2::Sha384),
                "sha512" => verify!(sha2::Sha512),
                _ => false,
            }))
        }
        "encrypt" => {
            let k = pub_of(2)?;
            let data = arg(a, 3).bytes()?;
            let label = arg(a, 4).bytes().unwrap_or_default();
            let mut rng = rsa::rand_core::OsRng;
            with_hash!(Hh => {
                let pad = if label.is_empty() { Oaep::new::<Hh>() } else { Oaep::new_with_label::<Hh, _>(String::from_utf8_lossy(&label).to_string()) };
                Ok(Data::Bytes(k.encrypt(&mut rng, pad, &data).map_err(fail)?))
            })
        }
        "decrypt" => {
            let k = priv_of(2)?;
            let data = arg(a, 3).bytes()?;
            let label = arg(a, 4).bytes().unwrap_or_default();
            with_hash!(Hh => {
                let pad = if label.is_empty() { Oaep::new::<Hh>() } else { Oaep::new_with_label::<Hh, _>(String::from_utf8_lossy(&label).to_string()) };
                Ok(Data::Bytes(k.decrypt(pad, &data).map_err(fail)?))
            })
        }
        other => Err(bad("ERR_CRYPTO", format!("unknown rsa op {other}"))),
    }
}
