const out = [];
const show = v => Object.is(v, -0) ? '-0' : typeof v === 'string' ? JSON.stringify(v) : String(v);
const strs = ['', 'a', 'hello world', 'héllo', '😀x', 'aaa', 'abcabc'];
const idx = [0, 1, -1, 2, 1.7, -0.5, -1.5, 3, 100, -100, NaN, Infinity, -Infinity, -0, 1e10];
for (const s of strs) {
  for (const i of idx) {
    out.push([s.charCodeAt(i), s.charAt(i), s.codePointAt(i), s.at(i), s.slice(i), s.substring(i), s.slice(i, -1), s.slice(1, i), s.substring(i, 2), s.substring(5, i)].map(show).join(' '));
  }
  out.push([s.charCodeAt(), s.charAt(), s.codePointAt(), s.at(), s.slice(), s.substring()].map(show).join(' '));
}
const needles = ['', 'a', 'b', 'abc', 'o w', 'x', 'llo', '\ude00', 'hello world!'];
for (const s of strs) {
  for (const n of needles) {
    out.push([s.indexOf(n), s.includes(n), s.startsWith(n), s.endsWith(n), s.indexOf(n, 2), s.indexOf(n, -5), s.indexOf(n, 99), s.includes(n, 1), s.startsWith(n, 1), s.endsWith(n, 3), s.endsWith(n, -1), s.startsWith(n, NaN), s.indexOf(n, NaN)].map(show).join(' '));
  }
}
out.push(['abc'.indexOf(undefined), 'undefined'.indexOf(), 'null'.includes(null), 'a1'.indexOf(1), 'xtrue'.endsWith(true), 'abc'.charAt('1'), 'abc'.slice('1', '2'), 'abc'.substring(null, undefined), 'abc'.at('-1')].map(show).join(' '));
try { 'abc'.startsWith(/a/); } catch (e) { out.push(e.constructor.name); }
try { 'abc'.includes(/a/); } catch (e) { out.push(e.constructor.name); }
try { String.prototype.charAt.call(null, 0); } catch (e) { out.push(e.constructor.name); }
out.push([String.prototype.charCodeAt.call(123, 1), String.prototype.slice.call(true, 1), String.prototype.indexOf.call([1, 2], ',')].map(show).join(' '));
const order = [];
const o = (n, v) => ({ valueOf() { order.push(n); return v; }, toString() { order.push(n); return String(v); } });
out.push(show('abcdef'.slice(o('a', 1), o('b', 3))) + ' ' + order.join(''));
order.length = 0;
out.push(show('abcdef'.indexOf(o('n', 'c'), o('p', 1))) + ' ' + order.join(''));
let acc = 0;
let text = '';
for (let i = 0; i < 300; i++) text += String.fromCharCode(97 + (i * 7) % 26);
for (let r = 0; r < 50; r++) {
  for (let i = 0; i < text.length; i++) {
    acc += text.charCodeAt(i) + (text.charAt(i) === 'a' ? 1 : 0) + text.codePointAt(i) + (text.at(-i - 1) === 'z' ? 3 : 0);
    if (text.startsWith('ah', i)) acc += 5;
    if (text.endsWith('q', i)) acc += 7;
  }
  acc += text.indexOf('xyz') + text.indexOf('hov', r) + (text.includes('aho') ? 1 : 0) + text.slice(r, r + 10).length + text.substring(r * 2, r).length;
}
out.push(acc);
const save = String.prototype.charCodeAt;
String.prototype.charCodeAt = function (i) { return 'patched' + i; };
function useCca(s) { return s.charCodeAt(0); }
out.push(useCca('a'));
String.prototype.charCodeAt = save;
out.push(useCca('a'));
const fake = { charCodeAt: i => 'fake' + i, slice: () => 'fs', indexOf: () => 'fi' };
out.push(fake.charCodeAt(1) + fake.slice(1) + fake.indexOf('a'));
out.push(['a', 'b', 'c'].slice(1).join('') + ' ' + [1, 2, 3].indexOf(2) + ' ' + [1, 2, 3].includes(3) + ' ' + ['x'].at(-1));
console.log(out.join('\n'));
