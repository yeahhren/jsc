function outer() {
  const x = "m";
  function make() {
    return class {
      constructor(c) {
        this.m = x + c;
      }
    };
  }
  const K = make();
  return new K("T").m;
}
console.log(outer());

function factory() {
  const prefix = "p:";
  let count = 0;
  const mk = () =>
    class {
      constructor(v) {
        count++;
        this.v = prefix + v;
      }
      get n() {
        return count;
      }
      static of(v) {
        return new this(v);
      }
    };
  const A = mk();
  const B = mk();
  const a = new A(1);
  const b = B.of(2);
  return [a.v, b.v, a.n, b.n].join(",");
}
console.log(factory());

function errors() {
  const table = { E1: "first", E2: "second" };
  function makeError(Base) {
    return class extends Base {
      constructor(code, ...args) {
        super(message(code, args));
        this.code = code;
      }
      get name() {
        return `${this.constructor.name} [${this.code}]`;
      }
    };
  }
  function message(code, args) {
    return args.length ? `${table[code]} ${args.join(" ")}` : table[code];
  }
  const E = makeError(Error);
  const T = makeError(TypeError);
  const e = new E("E1");
  const t = new T("E2", "x", "y");
  return [e.message, t.message, e instanceof Error, t instanceof TypeError].join("|");
}
console.log(errors());

function nested() {
  const a = 1;
  return function () {
    const b = 2;
    return function () {
      return class {
        constructor() {
          this.s = a + b;
        }
        field = a * 10;
      };
    };
  };
}
const C = nested()()();
const c = new C();
console.log(c.s, c.field);
