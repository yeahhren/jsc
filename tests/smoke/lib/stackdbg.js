function inner() { return new Error("boom"); }
function middle() { return inner(); }
function outer() { return middle(); }
console.log(outer().stack);
