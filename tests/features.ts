class Vec2 {
  x: number;
  y: number;
  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
  add(o: Vec2): Vec2 {
    return new Vec2(this.x + o.x, this.y + o.y);
  }
  len(): number {
    return Math.sqrt(this.x * this.x + this.y * this.y);
  }
}

class Node {
  value: number;
  next: Node | null;
  constructor(value: number, next: Node | null) {
    this.value = value;
    this.next = next;
  }
}

interface Point { x: number; y: number }

function sumList(head: Node | null): number {
  let total = 0;
  let cur = head;
  while (cur !== null) {
    total += cur.value;
    cur = cur.next;
  }
  return total;
}

function describe(n: number): string {
  switch (n) {
    case 1: return "one";
    case 2: return "two";
    default: return "many";
  }
}

function maxOf(xs: number[]): number {
  let m = xs[0];
  for (const x of xs) {
    if (x > m) m = x;
  }
  return m;
}

const a = new Vec2(3, 4);
const b = a.add(new Vec2(1, 1));
console.log("len", a.len(), b.x, b.y);

let list: Node | null = null;
for (let i = 1; i <= 5; i++) {
  list = new Node(i, list);
}
console.log("sum", sumList(list));

const names: string[] = ["alice", "bob", "carol"];
names.push("dave");
console.log(names, names.length);
console.log(names.join("-").toUpperCase());

const nums = [5, 3, 9, 1, 7];
console.log("max", maxOf(nums));
nums.sort((p, q) => p - q);
console.log(nums);

const p: Point = { x: 10, y: 20 };
p.x += 5;
console.log(p);
console.log(`template ${p.x} and ${names[1]} and ${1 / 3}`);
console.log(describe(1), describe(2), describe(3));

let s = "";
for (let i = 0; i < 5; i++) {
  s += i;
}
console.log(s, s.length, s.charAt(2), s.slice(1, 3), s.indexOf("3"));

const flags = [true, false, true];
console.log(flags, 7 % 3, 2 ** 10, -5 % 3, 0.1 + 0.2);
console.log(a);
console.log(list);
const maybe: Vec2 | null = null;
console.log(maybe === null ? "none" : "some", maybe ?? a);