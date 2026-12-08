function reset(o) { o.length = 0; o[0] = 1; return o.length; }
console.log(reset([1, 2]), reset([1, 2]), reset([5]), reset([]));
function refill(o, n) { o.length = 0; for (let i = 0; i < n; i++) o[i] = i; return o.length; }
const d = [];
console.log(refill(d, 2), refill(d, 1), refill(d, 3), d);
const q = [1, 2, 3];
q.length = 1;
q[1] = 9;
console.log(q, q.length);
