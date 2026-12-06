(function (lib) {
  'use strict';
  const { apply, install, hidden, TypeErrorCtor, RangeErrorCtor, isObject, newCapability } = lib;
  const toStringTag = Symbol.toStringTag;
  const TypedArray = Object.getPrototypeOf(Int8Array);
  const tagGetter = Object.getOwnPropertyDescriptor(TypedArray.prototype, toStringTag).get;
  const bufferGetter = Object.getOwnPropertyDescriptor(TypedArray.prototype, 'buffer').get;
  const lengthGetter = Object.getOwnPropertyDescriptor(TypedArray.prototype, 'length').get;
  const byteOffsetGetter = Object.getOwnPropertyDescriptor(TypedArray.prototype, 'byteOffset').get;
  const sharedByteLength = Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, 'byteLength').get;
  const bigIntCtor = BigInt;
  const numberCtor = Number;
  const isInteger = Number.isInteger;
  const now = Date.now;
  const setTimer = setTimeout;
  const arrayPush = Array.prototype.push;
  const arraySplice = Array.prototype.splice;
  const weakGet = WeakMap.prototype.get;
  const weakSet = WeakMap.prototype.set;
  const toIntegerOrInfinity = (v) => {
    const n = numberCtor(v);
    if (n !== n) return 0;
    if (n === Infinity || n === -Infinity) return n;
    return n < 0 ? Math.ceil(n) + 0 : Math.floor(n) + 0;
  };
  const integerKinds = {
    Int8Array: true,
    Uint8Array: true,
    Int16Array: true,
    Uint16Array: true,
    Int32Array: true,
    Uint32Array: true,
    BigInt64Array: true,
    BigUint64Array: true,
  };
  const constructors = {
    Int8Array,
    Uint8Array,
    Int16Array,
    Uint16Array,
    Int32Array,
    Uint32Array,
    BigInt64Array,
    BigUint64Array,
  };
  const waiters = new WeakMap();

  function kindOf(ta, waitable, mutating) {
    const tag = isObject(ta) ? apply(tagGetter, ta, []) : undefined;
    if (tag === undefined) throw new TypeErrorCtor('argument is not a typed array');
    if (waitable) {
      if (tag !== 'Int32Array' && tag !== 'BigInt64Array') throw new TypeErrorCtor('invalid typed array type');
    } else if (integerKinds[tag] !== true) {
      throw new TypeErrorCtor('invalid typed array type');
    }
    const buffer = apply(bufferGetter, ta, []);
    if (isDetached(buffer)) throw new TypeErrorCtor('typed array is detached');
    if (mutating && buffer.immutable === true) throw new TypeErrorCtor('buffer is immutable');
    return tag;
  }

  function isDetached(buffer) {
    try {
      return buffer.detached === true;
    } catch (_) {
      return false;
    }
  }

  function accessIndex(ta, index) {
    const length = apply(lengthGetter, ta, []);
    const n = toIntegerOrInfinity(index);
    if (n < 0 || n === Infinity || n >= length) throw new RangeErrorCtor('index out of range');
    return n;
  }

  function revalidate(ta) {
    const buffer = apply(bufferGetter, ta, []);
    if (isDetached(buffer)) throw new TypeErrorCtor('typed array is detached');
  }

  function coerce(tag, value) {
    if (tag === 'BigInt64Array' || tag === 'BigUint64Array') return bigIntCtor(value);
    return toIntegerOrInfinity(value);
  }

  function operation(name, combine) {
    const method = {
      [name](typedArray, index, value) {
        const tag = kindOf(typedArray, false, true);
        const i = accessIndex(typedArray, index);
        const v = coerce(tag, value);
        revalidate(typedArray);
        const old = typedArray[i];
        typedArray[i] = combine(old, v);
        return old;
      },
    }[name];
    return method;
  }

  function isShared(ta) {
    const buffer = apply(bufferGetter, ta, []);
    try {
      apply(sharedByteLength, buffer, []);
      return true;
    } catch (_) {
      return false;
    }
  }

  function waitTimeout(timeout) {
    const t = numberCtor(timeout);
    if (t !== t) return Infinity;
    return t < 0 ? 0 : t;
  }

  function waiterList(ta, i) {
    const buffer = apply(bufferGetter, ta, []);
    let table = apply(weakGet, waiters, [buffer]);
    if (table === undefined) {
      table = {};
      apply(weakSet, waiters, [buffer, table]);
    }
    const key = apply(byteOffsetGetter, ta, []) + i * ta.BYTES_PER_ELEMENT;
    if (table[key] === undefined) table[key] = [];
    return table[key];
  }

  function prepareWait(ta, index, value, timeout) {
    const tag = kindOf(ta, true);
    if (!isShared(ta)) throw new TypeErrorCtor('typed array is not backed by a shared buffer');
    const i = accessIndex(ta, index);
    const v = coerce(tag, value);
    const t = waitTimeout(timeout);
    return { i, v, t, tag };
  }

  const methods = {
    add: operation('add', (a, b) => a + b),
    and: operation('and', (a, b) => a & b),
    or: operation('or', (a, b) => a | b),
    xor: operation('xor', (a, b) => a ^ b),
    sub: operation('sub', (a, b) => a - b),
    exchange: operation('exchange', (a, b) => b),

    compareExchange(typedArray, index, expectedValue, replacementValue) {
      const tag = kindOf(typedArray, false, true);
      const i = accessIndex(typedArray, index);
      const expected = coerce(tag, expectedValue);
      const replacement = coerce(tag, replacementValue);
      revalidate(typedArray);
      const scratch = new constructors[tag](1);
      scratch[0] = expected;
      const old = typedArray[i];
      if (old === scratch[0]) typedArray[i] = replacement;
      return old;
    },

    isLockFree(size) {
      const n = toIntegerOrInfinity(size);
      return n === 1 || n === 2 || n === 4 || n === 8;
    },

    load(typedArray, index) {
      kindOf(typedArray, false);
      const i = accessIndex(typedArray, index);
      revalidate(typedArray);
      return typedArray[i];
    },

    store(typedArray, index, value) {
      const tag = kindOf(typedArray, false, true);
      const i = accessIndex(typedArray, index);
      const v = coerce(tag, value);
      revalidate(typedArray);
      typedArray[i] = v;
      return v;
    },

    notify(typedArray, index, count) {
      kindOf(typedArray, true);
      const i = accessIndex(typedArray, index);
      let c = Infinity;
      if (count !== undefined) {
        c = toIntegerOrInfinity(count);
        if (c < 0) c = 0;
      }
      if (!isShared(typedArray)) return 0;
      const list = waiterList(typedArray, i);
      const woken = apply(arraySplice, list, [0, c === Infinity ? list.length : c]);
      for (let k = 0; k < woken.length; k++) woken[k]('ok');
      return woken.length;
    },

    wait(typedArray, index, value, timeout) {
      const { i, v, t } = prepareWait(typedArray, index, value, timeout);
      if (typedArray[i] !== v) return 'not-equal';
      const end = now() + t;
      while (now() < end) {}
      return 'timed-out';
    },

    waitAsync(typedArray, index, value, timeout) {
      const { i, v, t } = prepareWait(typedArray, index, value, timeout);
      if (typedArray[i] !== v) return { async: false, value: 'not-equal' };
      if (t === 0) return { async: false, value: 'timed-out' };
      const capability = newCapability(Promise);
      const list = waiterList(typedArray, i);
      let settled = false;
      const wake = (outcome) => {
        if (settled) return;
        settled = true;
        capability.resolve(outcome);
      };
      apply(arrayPush, list, [wake]);
      if (t !== Infinity) {
        setTimer(() => {
          const at = list.indexOf(wake);
          if (at >= 0) apply(arraySplice, list, [at, 1]);
          wake('timed-out');
        }, t);
      }
      return { async: true, value: capability.promise };
    },

    pause() {
      const iterationNumber = arguments[0];
      if (iterationNumber !== undefined && (typeof iterationNumber !== 'number' || !isInteger(iterationNumber))) {
        throw new TypeErrorCtor('iterationNumber must be an integral number');
      }
    },
  };

  const atomics = {};
  install(atomics, methods, false);
  Object.defineProperty(atomics, toStringTag, { value: 'Atomics', writable: false, enumerable: false, configurable: true });
  hidden(globalThis, 'Atomics', atomics);
})
