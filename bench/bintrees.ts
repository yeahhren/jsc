class TreeNode {
  left: TreeNode | null;
  right: TreeNode | null;
  constructor(left: TreeNode | null, right: TreeNode | null) {
    this.left = left;
    this.right = right;
  }
}

function make(depth: number): TreeNode {
  if (depth === 0) return new TreeNode(null, null);
  return new TreeNode(make(depth - 1), make(depth - 1));
}

function check(t: TreeNode): number {
  const l = t.left;
  const r = t.right;
  if (l === null || r === null) return 1;
  return 1 + check(l) + check(r);
}

const t0 = performance.now();
const maxDepth = 18;
const longLived = make(maxDepth);
let total = 0;
for (let d = 4; d <= maxDepth; d += 4) {
  const iters = 1 << (maxDepth - d + 4);
  let c = 0;
  for (let i = 0; i < iters; i++) {
    c += check(make(d));
  }
  total += c;
  console.log(iters, "trees of depth", d, "check", c);
}
console.log("long lived", check(longLived), "total", total, "ms=" + Math.round(performance.now() - t0));