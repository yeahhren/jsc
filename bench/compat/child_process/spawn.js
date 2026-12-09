'use strict';
const { add, addAsync, run } = require('../lib');
const cp = require('child_process');

const win = process.platform === 'win32';
const cmd = win ? 'cmd.exe' : 'true';
const args = win ? ['/c', 'exit', '0'] : [];

add('child_process.spawnSync_trivial', () => cp.spawnSync(cmd, args).status);
add('child_process.execFileSync_trivial', () => cp.execFileSync(cmd, args));
addAsync('child_process.spawn_trivial_exit', () =>
  new Promise((resolve, reject) => {
    const c = cp.spawn(cmd, args);
    c.on('error', reject);
    c.on('exit', resolve);
  })
);
addAsync('child_process.execFile_trivial', () =>
  new Promise((resolve, reject) => cp.execFile(cmd, args, (err, out) => (err ? reject(err) : resolve(out))))
);

run();
