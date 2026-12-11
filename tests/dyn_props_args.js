function mapped(a, b) {
  a = 10;
  arguments[1] = 20;
  return [a, b, arguments[0], arguments[1], arguments.length].join(",");
}
function unmappedStrict(a, b) {
  "use strict";
  a = 10;
  arguments[1] = 20;
  return [a, b, arguments[0], arguments[1], arguments.length].join(",");
}
function unmappedDefaults(a, b = 2) {
  a = 10;
  return [a, b, arguments[0], arguments[1], arguments.length].join(",");
}
function rest(a, ...r) {
  return [a, r.length, arguments.length, arguments[arguments.length - 1]].join(",");
}
function shape() {
  const d = Object.getOwnPropertyDescriptor(arguments, "length");
  const c = Object.getOwnPropertyDescriptor(arguments, "callee");
  return [
    Object.keys(arguments).join(":"),
    JSON.stringify(arguments),
    d.writable, d.enumerable, d.configurable,
    typeof c.value, c.enumerable,
    arguments[Symbol.iterator] === Array.prototype.values,
    [...arguments].join(":"),
    Object.prototype.toString.call(arguments),
    Reflect.ownKeys(arguments).length,
    arguments.callee === shape,
  ].join(",");
}
function strictShape() {
  "use strict";
  const c = Object.getOwnPropertyDescriptor(arguments, "callee");
  let threw = false;
  try {
    arguments.callee;
  } catch (e) {
    threw = e instanceof TypeError;
  }
  return [typeof c.get, c.get === c.set, threw, Reflect.ownKeys(arguments).map(String).join(":")].join(",");
}
function mutate() {
  arguments.length = 1;
  arguments.extra = 5;
  delete arguments[0];
  arguments[3] = "d";
  return [Array.prototype.slice.call(arguments).join(":"), Object.keys(arguments).join(":"), arguments.length].join(",");
}
function deleteMapped(a) {
  delete arguments[0];
  arguments[0] = 5;
  a = 7;
  return [a, arguments[0]].join(",");
}
function sum() {
  let s = 0;
  for (let i = 0; i < arguments.length; i++) s += arguments[i];
  return s;
}

const out = new Set();
let total = 0;
for (let i = 0; i < 3000; i++) {
  out.add([mapped(1, 2), mapped(1), unmappedStrict(1, 2), unmappedDefaults(1), rest(1, 2, 3), shape(7, "x"), strictShape(1), mutate(1, 2, 3), deleteMapped(1)].join(" | "));
  total += sum(i, 1, 2) + sum() + sum(i);
}
for (const s of out) console.log(s);
console.log(total);
