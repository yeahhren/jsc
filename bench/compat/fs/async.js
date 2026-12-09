'use strict';
const { addAsync, run, makeText } = require('../lib');
const fs = require('fs');
const os = require('os');
const path = require('path');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'overture-bench-fsa-'));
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
const fsp = fs.promises;

function cb(fn, ...args) {
  return new Promise((resolve, reject) => fn(...args, (err, v) => (err ? reject(err) : resolve(v))));
}

addAsync('fs.promises.readFile_1k', () => fsp.readFile(small));
addAsync('fs.promises.readFile_64k', () => fsp.readFile(big));
addAsync('fs.promises.readFile_1k_utf8', () => fsp.readFile(small, 'utf8'));
addAsync('fs.promises.writeFile_1k', () => fsp.writeFile(out, text1k));
addAsync('fs.promises.writeFile_64k', () => fsp.writeFile(out, data64k));
addAsync('fs.promises.stat', () => fsp.stat(small));
addAsync('fs.promises.readdir_100', () => fsp.readdir(listing));
addAsync('fs.promises.access', () => fsp.access(small));
addAsync('fs.callback.readFile_1k', () => cb(fs.readFile, small));
addAsync('fs.callback.stat', () => cb(fs.stat, small));
addAsync('fs.callback.readdir_100', () => cb(fs.readdir, listing));

run(() => fs.rmSync(dir, { recursive: true, force: true }));
