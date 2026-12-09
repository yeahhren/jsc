'use strict';
const { add, run } = require('../lib');
const path = require('path');

const p1 = '/usr/local/lib/node_modules/some-package/dist/index.js';
const messy = '/a/./b/../c//d/e/../../f/./g.txt';
const rel1 = '/data/projects/app/src/components';
const rel2 = '/data/projects/lib/dist/utils/index.js';

add('path.join_3', () => path.join('/a/b', '../c', './d.txt'));
add('path.join_5', () => path.join('alpha', 'beta', 'gamma', 'delta', 'file.txt'));
add('path.resolve_relative', () => path.resolve('a/b', '../c', 'd.txt'));
add('path.resolve_absolute', () => path.resolve('/x/y', '/z', 'w.txt'));
add('path.normalize', () => path.normalize(messy));
add('path.relative', () => path.relative(rel1, rel2));
add('path.dirname', () => path.dirname(p1));
add('path.basename', () => path.basename(p1, '.js'));
add('path.extname', () => path.extname(p1));
add('path.parse', () => path.parse(p1));
add('path.format', () => path.format({ dir: '/home/user', name: 'file', ext: '.txt' }));
add('path.isAbsolute', () => path.isAbsolute(p1));
add('path.posix.join_3', () => path.posix.join('/a/b', '../c', './d.txt'));
add('path.win32.join_3', () => path.win32.join('C:\\a\\b', '..\\c', '.\\d.txt'));
add('path.win32.resolve', () => path.win32.resolve('C:\\x\\y', '..\\z', 'w.txt'));

run();
