import { add } from "./math";

interface Point { x: number; y: number }

const p: Point = { x: add(1, 2), y: 4 };
console.log("built:" + (p.x + p.y));
