import { dlopen, FFIType, JSCallback, ptr, CString, read, suffix } from "bun:ffi";

const libc = process.platform === "win32" ? "msvcrt.dll" : process.platform === "darwin" ? "libSystem.B.dylib" : "libc.so.6";
const { symbols } = dlopen(libc, {
  abs: { args: [FFIType.i32], returns: FFIType.i32 },
  strlen: { args: [FFIType.cstring], returns: FFIType.u64 },
  toupper: { args: ["i32"], returns: "i32" },
  qsort: { args: ["ptr", "u64", "u64", "ptr"], returns: "void" },
  memcmp: { args: ["ptr", "ptr", "u64"], returns: "i32" },
});

const libm = process.platform === "linux" ? "libm.so.6" : libc;
const math = dlopen(libm, { sqrt: { args: [FFIType.f64], returns: FFIType.f64 } }).symbols;

console.log(symbols.abs(-42), math.sqrt(144), symbols.strlen("overture"), String.fromCharCode(symbols.toupper(97)));

const data = new Int32Array([5, 3, 9, 1, 7]);
let calls = 0;
const cmp = new JSCallback(
  (a: number, b: number) => {
    calls++;
    return read.i32(a) - read.i32(b);
  },
  { args: ["ptr", "ptr"], returns: "i32" },
);
symbols.qsort(ptr(data), data.length, 4, cmp.ptr);
console.log(Array.from(data), calls > 0);
cmp.close();

console.log(symbols.memcmp(new Uint8Array([1, 2, 3]), new Uint8Array([1, 2, 4]), 3) < 0);
console.log(typeof suffix, typeof CString);
