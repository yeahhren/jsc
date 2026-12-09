'use strict';
const { add, run, makeText } = require('../lib');
const crypto = require('crypto');

const data1k = Buffer.from(makeText(1024));
const data64k = Buffer.from(makeText(65536));
const key = Buffer.from('0123456789abcdef0123456789abcdef');

add('crypto.sha256_1k_hex', () => crypto.createHash('sha256').update(data1k).digest('hex'));
add('crypto.sha256_64k_hex', () => crypto.createHash('sha256').update(data64k).digest('hex'));
add('crypto.sha256_small_string', () => crypto.createHash('sha256').update('hello world').digest('hex'));
add('crypto.md5_1k_hex', () => crypto.createHash('md5').update(data1k).digest('hex'));
add('crypto.sha1_1k_hex', () => crypto.createHash('sha1').update(data1k).digest('hex'));
add('crypto.sha512_1k_hex', () => crypto.createHash('sha512').update(data1k).digest('hex'));
add('crypto.sha256_1k_buffer', () => crypto.createHash('sha256').update(data1k).digest());
add('crypto.hmac_sha256_1k', () => crypto.createHmac('sha256', key).update(data1k).digest('hex'));
add('crypto.hmac_sha256_small', () => crypto.createHmac('sha256', key).update('hello world').digest('hex'));
add('crypto.randomBytes_16', () => crypto.randomBytes(16));
add('crypto.randomBytes_1k', () => crypto.randomBytes(1024));
add('crypto.randomUUID', () => crypto.randomUUID());
add('crypto.randomInt', () => crypto.randomInt(1000000));
add('crypto.timingSafeEqual_32', () => crypto.timingSafeEqual(key, key));
add('crypto.webcrypto_getRandomValues_32', () => crypto.webcrypto.getRandomValues(new Uint8Array(32)));

run();
