(function (lib) {
  'use strict';
  const { install, TypeErrorCtor } = lib;
  const bigint = BigInt;
  const float = new Float64Array(1);
  const bits = new BigUint64Array(float.buffer);
  const FRACTION = (1n << 52n) - 1n;
  const IMPLICIT = 1n << 52n;
  const GRID = 1074;

  function scaled(x) {
    float[0] = x;
    const raw = bits[0];
    const exponent = Number((raw >> 52n) & 0x7ffn);
    const fraction = raw & FRACTION;
    const magnitude = exponent === 0 ? fraction : fraction | IMPLICIT;
    const shift = exponent === 0 ? 0 : exponent - 1;
    const value = magnitude << bigint(shift);
    return raw >> 63n === 1n ? -value : value;
  }

  function lengthOf(n) {
    return n.toString(2).length;
  }

  function round(total) {
    const negative = total < 0n;
    const n = negative ? -total : total;
    const length = lengthOf(n);
    let result;
    if (length <= 53) {
      result = Number(n) * 2 ** -GRID;
    } else {
      const drop = length - 53;
      let mantissa = n >> bigint(drop);
      const rest = n & ((1n << bigint(drop)) - 1n);
      const half = 1n << bigint(drop - 1);
      if (rest > half || (rest === half && (mantissa & 1n) === 1n)) mantissa += 1n;
      const exponent = drop - GRID;
      if (exponent + 53 > 1024 || (exponent + 53 === 1024 && mantissa === 1n << 53n)) {
        result = Infinity;
      } else {
        result = Number(mantissa) * 2 ** exponent;
      }
    }
    return negative ? -result : result;
  }

  const methods = {
    sumPrecise(items) {
      let total = 0n;
      let nan = false;
      let positive = false;
      let negative = false;
      let onlyNegativeZero = true;
      for (const item of items) {
        if (typeof item !== 'number') throw new TypeErrorCtor('Math.sumPrecise requires numbers');
        if (item === 0 && 1 / item < 0) continue;
        if (item !== item) {
          nan = true;
        } else if (item === Infinity) {
          positive = true;
          onlyNegativeZero = false;
        } else if (item === -Infinity) {
          negative = true;
          onlyNegativeZero = false;
        } else {
          onlyNegativeZero = false;
          total += scaled(item);
        }
      }
      if (nan || (positive && negative)) return NaN;
      if (positive) return Infinity;
      if (negative) return -Infinity;
      if (total === 0n) return onlyNegativeZero ? -0 : 0;
      return round(total);
    },
  };

  install(Math, methods, false);
})
