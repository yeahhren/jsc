function helper() { return 1; }
function dead() { return helper() + 100; }
const unusedConst = { x: 1 };
export function used() { return 2; }
export function notUsed() { return dead(); }
