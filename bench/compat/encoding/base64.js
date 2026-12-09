'use strict';
const { add, run } = require('../lib');

let bin = '';
for (let i = 0; i < 1024; i++) bin += String.fromCharCode((i * 7) & 255);
const b64 = btoa(bin);
const small = 'hello world';
const smallB64 = btoa(small);

add('encoding.btoa_1k', () => btoa(bin));
add('encoding.atob_1k', () => atob(b64));
add('encoding.btoa_small', () => btoa(small));
add('encoding.atob_small', () => atob(smallB64));

run();
