'use strict';
const { add, addAsync, run, makeText } = require('../lib');
const crypto = require('crypto');

const data1k = Buffer.from(makeText(1024));
const key16 = Buffer.alloc(16, 1);
const key32 = Buffer.alloc(32, 2);
const iv16 = Buffer.alloc(16, 3);
const iv12 = Buffer.alloc(12, 4);
const subtle = crypto.webcrypto.subtle;

add('crypto.aes256cbc_encrypt_1k', () => {
  const c = crypto.createCipheriv('aes-256-cbc', key32, iv16);
  return Buffer.concat([c.update(data1k), c.final()]);
});
add('crypto.aes128gcm_encrypt_1k', () => {
  const c = crypto.createCipheriv('aes-128-gcm', key16, iv12);
  const enc = Buffer.concat([c.update(data1k), c.final()]);
  return enc.length + c.getAuthTag().length;
});
add('crypto.pbkdf2Sync_sha256_1000', () => crypto.pbkdf2Sync('password', 'salt', 1000, 32, 'sha256'));
add('crypto.scryptSync_n1024', () => crypto.scryptSync('password', 'salt', 32, { N: 1024, r: 8, p: 1 }));
addAsync('crypto.subtle_digest_sha256_1k', () => subtle.digest('SHA-256', data1k));

run();
