const nodeCrypto = require("node:crypto");
const { subtle } = globalThis.crypto;
const enc = new TextEncoder(), dec = new TextDecoder();
const sj = (o) => JSON.stringify(Object.fromEntries(Object.entries(o).sort(([a], [b]) => (a < b ? -1 : 1))));
const hex = (b) => Buffer.from(b).toString("hex");
const key32 = Buffer.alloc(32, 7), iv16 = Buffer.alloc(16, 3), iv12 = Buffer.alloc(12, 5);

for (const alg of ["aes-128-cbc", "aes-192-cbc", "aes-256-cbc", "aes-256-ctr"]) {
  const key = key32.subarray(0, Number(alg.split("-")[1]) / 8);
  const c = nodeCrypto.createCipheriv(alg, key, iv16);
  const ct = Buffer.concat([c.update("The quick brown fox jumps over the lazy dog"), c.final()]);
  const d = nodeCrypto.createDecipheriv(alg, key, iv16);
  console.log(alg, hex(ct), Buffer.concat([d.update(ct), d.final()]).toString());
}
{
  const c = nodeCrypto.createCipheriv("aes-256-gcm", key32, iv12);
  c.setAAD(Buffer.from("hdr"));
  const ct = Buffer.concat([c.update("secret message"), c.final()]);
  const tag = c.getAuthTag();
  console.log("gcm", hex(ct), hex(tag));
  const d = nodeCrypto.createDecipheriv("aes-256-gcm", key32, iv12);
  d.setAAD(Buffer.from("hdr")); d.setAuthTag(tag);
  console.log("gcm open", Buffer.concat([d.update(ct), d.final()]).toString());
  const bad = nodeCrypto.createDecipheriv("aes-256-gcm", key32, iv12);
  bad.setAAD(Buffer.from("hdr")); bad.setAuthTag(Buffer.alloc(16));
  bad.update(ct);
  try { bad.final(); console.log("gcm forged accepted"); } catch { console.log("gcm forged rejected"); }
}
{
  const c = nodeCrypto.createCipheriv("aes-128-cbc", key32.subarray(0, 16), iv16);
  c.setAutoPadding(false);
  console.log("nopad", hex(Buffer.concat([c.update(Buffer.alloc(32, 1)), c.final()])));
}

(async () => {
  const k = await subtle.importKey("raw", enc.encode("passphrase"), "PBKDF2", false, ["deriveBits", "deriveKey"]);
  console.log("pbkdf2", hex(await subtle.deriveBits({ name: "PBKDF2", salt: enc.encode("salt"), iterations: 2000, hash: "SHA-256" }, k, 256)));
  const hk = await subtle.importKey("raw", enc.encode("ikm"), "HKDF", false, ["deriveBits"]);
  console.log("hkdf", hex(await subtle.deriveBits({ name: "HKDF", salt: enc.encode("s"), info: enc.encode("i"), hash: "SHA-512" }, hk, 320)));

  const aes = await subtle.importKey("raw", key32, "AES-GCM", true, ["encrypt", "decrypt", "wrapKey", "unwrapKey"]);
  const ct = await subtle.encrypt({ name: "AES-GCM", iv: iv12, additionalData: enc.encode("aad") }, aes, enc.encode("webcrypto gcm"));
  console.log("subtle gcm", hex(ct), dec.decode(await subtle.decrypt({ name: "AES-GCM", iv: iv12, additionalData: enc.encode("aad") }, aes, ct)));
  try { await subtle.decrypt({ name: "AES-GCM", iv: iv12 }, aes, ct); console.log("gcm no-aad accepted"); } catch (e) { console.log("gcm no-aad", e.name); }
  const cbc = await subtle.importKey("raw", key32.subarray(0, 16), "AES-CBC", false, ["encrypt"]);
  console.log("subtle cbc", hex(await subtle.encrypt({ name: "AES-CBC", iv: iv16 }, cbc, enc.encode("block"))));
  const ctr = await subtle.importKey("raw", key32, "AES-CTR", false, ["encrypt"]);
  console.log("subtle ctr", hex(await subtle.encrypt({ name: "AES-CTR", counter: iv16, length: 64 }, ctr, enc.encode("stream"))));

  const hmac = await subtle.importKey("raw", enc.encode("k"), { name: "HMAC", hash: "SHA-384" }, true, ["sign", "verify"]);
  const sig = await subtle.sign("HMAC", hmac, enc.encode("m"));
  console.log("hmac", hex(sig), await subtle.verify("HMAC", hmac, sig, enc.encode("m")), await subtle.verify("HMAC", hmac, sig, enc.encode("x")));
  console.log("jwk", sj(await subtle.exportKey("jwk", hmac)));
  console.log("aes jwk", sj(await subtle.exportKey("jwk", aes)));

  const seed = Buffer.alloc(32, 9);
  const pkcs8 = Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), seed]);
  const ed = await subtle.importKey("pkcs8", pkcs8, "Ed25519", true, ["sign"]);
  const edsig = await subtle.sign("Ed25519", ed, enc.encode("hello"));
  console.log("ed25519", hex(edsig));
  const edjwk = await subtle.exportKey("jwk", ed);
  const edpub = await subtle.importKey("jwk", { kty: "OKP", crv: "Ed25519", x: edjwk.x }, "Ed25519", true, ["verify"]);
  console.log("ed verify", await subtle.verify("Ed25519", edpub, edsig, enc.encode("hello")), await subtle.verify("Ed25519", edpub, edsig, enc.encode("hellO")));
  console.log("ed spki", hex(await subtle.exportKey("spki", edpub)));

  for (const curve of ["P-256", "P-384"]) {
    const kp = await subtle.generateKey({ name: "ECDSA", namedCurve: curve }, true, ["sign", "verify"]);
    const s = await subtle.sign({ name: "ECDSA", hash: "SHA-256" }, kp.privateKey, enc.encode("data"));
    const raw = await subtle.exportKey("raw", kp.publicKey);
    const pub2 = await subtle.importKey("raw", raw, { name: "ECDSA", namedCurve: curve }, true, ["verify"]);
    const spki = await subtle.exportKey("spki", kp.publicKey);
    const pub3 = await subtle.importKey("spki", spki, { name: "ECDSA", namedCurve: curve }, true, ["verify"]);
    const pk8 = await subtle.exportKey("pkcs8", kp.privateKey);
    const priv2 = await subtle.importKey("pkcs8", pk8, { name: "ECDSA", namedCurve: curve }, true, ["sign"]);
    const s2 = await subtle.sign({ name: "ECDSA", hash: "SHA-384" }, priv2, enc.encode("data"));
    console.log(curve, s.byteLength, raw.byteLength, await subtle.verify({ name: "ECDSA", hash: "SHA-256" }, pub2, s, enc.encode("data")), await subtle.verify({ name: "ECDSA", hash: "SHA-256" }, pub3, s, enc.encode("tampered")), await subtle.verify({ name: "ECDSA", hash: "SHA-384" }, kp.publicKey, s2, enc.encode("data")));
    const a = await subtle.generateKey({ name: "ECDH", namedCurve: curve }, true, ["deriveBits"]);
    const b = await subtle.generateKey({ name: "ECDH", namedCurve: curve }, true, ["deriveBits"]);
    const x = await subtle.deriveBits({ name: "ECDH", public: b.publicKey }, a.privateKey, 256);
    const y = await subtle.deriveBits({ name: "ECDH", public: a.publicKey }, b.privateKey, 256);
    console.log("ecdh", curve, hex(x) === hex(y), x.byteLength);
    const jwk = await subtle.exportKey("jwk", kp.privateKey);
    const back = await subtle.importKey("jwk", jwk, { name: "ECDSA", namedCurve: curve }, true, ["sign"]);
    console.log("ec jwk", Object.keys(jwk).sort().join(","), (await subtle.exportKey("jwk", back)).d === jwk.d);
  }

  const rsaPair = await subtle.generateKey({ name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" }, true, ["sign", "verify"]);
  const rs = await subtle.sign("RSASSA-PKCS1-v1_5", rsaPair.privateKey, enc.encode("jwt"));
  const jwkPub = await subtle.exportKey("jwk", rsaPair.publicKey);
  const rsPub = await subtle.importKey("jwk", jwkPub, { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }, true, ["verify"]);
  console.log("rs256", rs.byteLength, jwkPub.alg, jwkPub.e, await subtle.verify("RSASSA-PKCS1-v1_5", rsPub, rs, enc.encode("jwt")), await subtle.verify("RSASSA-PKCS1-v1_5", rsPub, rs, enc.encode("jwT")));
  const pss = await subtle.generateKey({ name: "RSA-PSS", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" }, true, ["sign", "verify"]);
  const ps = await subtle.sign({ name: "RSA-PSS", saltLength: 32 }, pss.privateKey, enc.encode("pss"));
  console.log("ps256", ps.byteLength, await subtle.verify({ name: "RSA-PSS", saltLength: 32 }, pss.publicKey, ps, enc.encode("pss")), await subtle.verify({ name: "RSA-PSS", saltLength: 32 }, pss.publicKey, ps, enc.encode("psx")));
  const oaep = await subtle.generateKey({ name: "RSA-OAEP", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" }, true, ["encrypt", "decrypt"]);
  const oct = await subtle.encrypt({ name: "RSA-OAEP" }, oaep.publicKey, enc.encode("oaep message"));
  const privJwk = await subtle.exportKey("jwk", oaep.privateKey);
  const privBack = await subtle.importKey("jwk", privJwk, { name: "RSA-OAEP", hash: "SHA-256" }, true, ["decrypt"]);
  console.log("oaep", oct.byteLength, dec.decode(await subtle.decrypt({ name: "RSA-OAEP" }, privBack, oct)), Object.keys(privJwk).sort().join(","));

  const wrapped = await subtle.wrapKey("raw", aes, aes, { name: "AES-GCM", iv: iv12 });
  const unwrapped = await subtle.unwrapKey("raw", wrapped, aes, { name: "AES-GCM", iv: iv12 }, "AES-GCM", true, ["encrypt"]);
  console.log("wrap", wrapped.byteLength, hex(await subtle.exportKey("raw", unwrapped)) === hex(key32));
  console.log("digest", hex(await subtle.digest("SHA-1", enc.encode("abc"))), crypto.getRandomValues(new Uint8Array(8)).length, crypto.randomUUID().length, typeof CryptoKey, aes instanceof CryptoKey);
})();
