'use strict';
const { add, run, makeText } = require('../lib');
const fs = require('fs');
const os = require('os');
const path = require('path');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'overture-bench-fs-'));
const small = path.join(dir, 'small.txt');
const big = path.join(dir, 'big.bin');
const out = path.join(dir, 'out.bin');
const listing = path.join(dir, 'listing');
fs.mkdirSync(listing);
for (let i = 0; i < 100; i++) fs.writeFileSync(path.join(listing, 'file' + i + '.txt'), 'x');
const text1k = makeText(1024);
const data64k = Buffer.from(makeText(65536));
fs.writeFileSync(small, text1k);
fs.writeFileSync(big, data64k);
let n = 0;

add('fs.readFileSync_1k', () => fs.readFileSync(small));
add('fs.readFileSync_1k_utf8', () => fs.readFileSync(small, 'utf8'));
add('fs.readFileSync_64k', () => fs.readFileSync(big));
add('fs.writeFileSync_1k', () => fs.writeFileSync(out, text1k));
add('fs.writeFileSync_64k', () => fs.writeFileSync(out, data64k));
add('fs.statSync', () => fs.statSync(small));
add('fs.existsSync', () => fs.existsSync(small));
add('fs.readdirSync_100', () => fs.readdirSync(listing));
add('fs.readdirSync_100_withFileTypes', () => fs.readdirSync(listing, { withFileTypes: true }));
add('fs.openSync_closeSync', () => fs.closeSync(fs.openSync(small, 'r')));
add('fs.appendFileSync_small', () => fs.appendFileSync(path.join(dir, 'append.log'), 'line ' + n++ + '\n'));
add('fs.unlink_create', () => {
  const p = path.join(dir, 'tmp.txt');
  fs.writeFileSync(p, 'x');
  fs.unlinkSync(p);
});

run(() => fs.rmSync(dir, { recursive: true, force: true }));
