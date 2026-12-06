(function (lib) {
  'use strict';
  const { apply, install, TypeErrorCtor, RangeErrorCtor, isObject, getMethod, natives } = lib;
  const ObjectCtor = lib.ObjectCtor;
  const disposeSymbol = Symbol.dispose;
  const iteratorSymbol = Symbol.iterator;
  const isInteger = Number.isInteger;
  const ownKeys = Reflect.ownKeys;
  const getOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
  const create = Object.create;
  const arrayPush = Array.prototype.push;
  const arraySlice = Array.prototype.slice;
  const arrayShift = Array.prototype.shift;
  const arrayJoin = Array.prototype.join;
  const DONE = {};
  const MAX_SAFE = 9007199254740991;
  const MAX_CHUNK = 4294967295;

  function stepValue(rec) {
    const result = apply(rec.next, rec.iter, []);
    if (!isObject(result)) throw new TypeErrorCtor('iterator result is not an object');
    if (result.done) return DONE;
    return result.value;
  }

  function closeThrow(iter, error) {
    try {
      const method = getMethod(iter, 'return');
      if (method !== undefined) apply(method, iter, []);
    } catch (_) {}
    throw error;
  }

  function closeNormal(iter) {
    const method = getMethod(iter, 'return');
    if (method === undefined) return;
    const result = apply(method, iter, []);
    if (!isObject(result)) throw new TypeErrorCtor('iterator return result is not an object');
  }

  function closeAll(recs, threw, error) {
    let failed = threw;
    let reason = error;
    for (let i = recs.length - 1; i >= 0; i--) {
      try {
        closeNormal(recs[i].iter);
      } catch (e) {
        if (!failed) {
          failed = true;
          reason = e;
        }
      }
    }
    if (failed) throw reason;
  }

  function directRecord(iter) {
    return { iter, next: iter.next, done: false };
  }

  function requireObject(value, what) {
    if (!isObject(value)) throw new TypeErrorCtor(what + ' called on non-object');
    return value;
  }

  function validateSize(O, size) {
    if (typeof size !== 'number') closeThrow(O, new TypeErrorCtor('size must be a number'));
    if (!isInteger(size)) closeThrow(O, new TypeErrorCtor('size must be an integer'));
    if (size < 1 || size > MAX_CHUNK) closeThrow(O, new RangeErrorCtor('size out of range'));
    return size;
  }

  function flattenable(value) {
    if (!isObject(value)) throw new TypeErrorCtor('value is not an object');
    const method = getMethod(value, iteratorSymbol);
    const iter = method === undefined ? value : apply(method, value, []);
    if (!isObject(iter)) throw new TypeErrorCtor('iterator is not an object');
    return directRecord(iter);
  }

  function getIterator(value) {
    const method = value[iteratorSymbol];
    if (typeof method !== 'function') throw new TypeErrorCtor('value is not iterable');
    const iter = apply(method, value, []);
    if (!isObject(iter)) throw new TypeErrorCtor('iterator is not an object');
    return directRecord(iter);
  }

  function zipOptions(iterables, options) {
    if (!isObject(iterables)) throw new TypeErrorCtor('iterables must be an object');
    if (options !== undefined && !isObject(options)) throw new TypeErrorCtor('options must be an object');
    let mode = options === undefined ? undefined : options.mode;
    if (mode === undefined) mode = 'shortest';
    if (mode !== 'shortest' && mode !== 'longest' && mode !== 'strict') throw new TypeErrorCtor('invalid mode');
    let padding;
    if (mode === 'longest' && options !== undefined) {
      padding = options.padding;
      if (padding !== undefined && !isObject(padding)) throw new TypeErrorCtor('padding must be an object');
    }
    return { mode, padding };
  }

  function zipHelper(recs, mode, padding, keys) {
    const count = recs.length;
    const open = [];
    for (let i = 0; i < count; i++) apply(arrayPush, open, [recs[i]]);
    function remove(rec) {
      rec.done = true;
      const at = open.indexOf(rec);
      if (at >= 0) open.splice(at, 1);
    }
    function pull(rec) {
      try {
        return stepValue(rec);
      } catch (e) {
        remove(rec);
        return closeAll(open, true, e);
      }
    }
    function shape(values) {
      if (keys === undefined) return values;
      const out = create(null);
      for (let i = 0; i < count; i++) {
        ObjectCtor.defineProperty(out, keys[i], { value: values[i], writable: true, enumerable: true, configurable: true });
      }
      return out;
    }
    function step() {
      if (count === 0) return DONE;
      const values = [];
      for (let i = 0; i < count; i++) {
        const rec = recs[i];
        if (rec.done) {
          apply(arrayPush, values, [padding[i]]);
          continue;
        }
        const v = pull(rec);
        if (v !== DONE) {
          apply(arrayPush, values, [v]);
          continue;
        }
        remove(rec);
        if (mode === 'shortest') {
          closeAll(open, false);
          return DONE;
        }
        if (mode === 'strict') {
          if (i !== 0) closeAll(open, true, new TypeErrorCtor('iterators have different lengths'));
          for (let k = 1; k < count; k++) {
            const r = pull(recs[k]);
            if (r === DONE) {
              remove(recs[k]);
            } else {
              closeAll(open, true, new TypeErrorCtor('iterators have different lengths'));
            }
          }
          return DONE;
        }
        if (open.length === 0) return DONE;
        apply(arrayPush, values, [padding[i]]);
      }
      return shape(values);
    }
    function close() {
      closeAll(open, false);
    }
    return natives.helper(step, close, DONE);
  }

  function paddingList(paddingOption, recs, keys) {
    const count = recs.length;
    const padding = [];
    if (paddingOption === undefined) {
      for (let i = 0; i < count; i++) apply(arrayPush, padding, [undefined]);
      return padding;
    }
    if (keys !== undefined) {
      for (let i = 0; i < count; i++) {
        let value;
        try {
          value = paddingOption[keys[i]];
        } catch (e) {
          closeAll(recs, true, e);
        }
        apply(arrayPush, padding, [value]);
      }
      return padding;
    }
    let paddingRec;
    try {
      paddingRec = getIterator(paddingOption);
    } catch (e) {
      closeAll(recs, true, e);
    }
    let using = true;
    for (let i = 0; i < count; i++) {
      if (using) {
        let v;
        try {
          v = stepValue(paddingRec);
        } catch (e) {
          closeAll(recs, true, e);
        }
        if (v === DONE) {
          using = false;
          apply(arrayPush, padding, [undefined]);
        } else {
          apply(arrayPush, padding, [v]);
        }
      } else {
        apply(arrayPush, padding, [undefined]);
      }
    }
    if (using) {
      try {
        closeNormal(paddingRec.iter);
      } catch (e) {
        closeAll(recs, true, e);
      }
    }
    return padding;
  }

  const statics = {
    concat(...items) {
      const sources = [];
      for (let i = 0; i < items.length; i++) {
        const item = items[i];
        if (!isObject(item)) throw new TypeErrorCtor('Iterator.concat argument is not an object');
        const method = getMethod(item, iteratorSymbol);
        if (method === undefined) throw new TypeErrorCtor('Iterator.concat argument is not iterable');
        apply(arrayPush, sources, [{ item, method }]);
      }
      let index = 0;
      let current = null;
      function step() {
        for (;;) {
          if (current === null) {
            if (index >= sources.length) return DONE;
            const source = sources[index++];
            const iter = apply(source.method, source.item, []);
            if (!isObject(iter)) throw new TypeErrorCtor('iterator is not an object');
            current = directRecord(iter);
          }
          const v = stepValue(current);
          if (v !== DONE) return v;
          current = null;
        }
      }
      function close() {
        if (current !== null) closeNormal(current.iter);
      }
      return natives.helper(step, close, DONE);
    },

    zip(iterables) {
      const { mode, padding: paddingOption } = zipOptions(iterables, arguments[1]);
      const input = getIterator(iterables);
      const recs = [];
      for (;;) {
        let v;
        try {
          v = stepValue(input);
        } catch (e) {
          closeAll(recs, true, e);
        }
        if (v === DONE) break;
        try {
          apply(arrayPush, recs, [flattenable(v)]);
        } catch (e) {
          closeAll([input, ...recs], true, e);
        }
      }
      const padding = mode === 'longest' ? paddingList(paddingOption, recs, undefined) : undefined;
      return zipHelper(recs, mode, padding, undefined);
    },

    zipKeyed(iterables) {
      const { mode, padding: paddingOption } = zipOptions(iterables, arguments[1]);
      const keys = [];
      const recs = [];
      const all = ownKeys(iterables);
      for (let i = 0; i < all.length; i++) {
        const key = all[i];
        try {
          const desc = getOwnPropertyDescriptor(iterables, key);
          if (desc === undefined || !desc.enumerable) continue;
          const value = iterables[key];
          if (value === undefined) continue;
          apply(arrayPush, recs, [flattenable(value)]);
          apply(arrayPush, keys, [key]);
        } catch (e) {
          closeAll(recs, true, e);
        }
      }
      const padding = mode === 'longest' ? paddingList(paddingOption, recs, keys) : undefined;
      return zipHelper(recs, mode, padding, keys);
    },
  };

  const methods = {
    includes(searchElement) {
      const O = requireObject(this, 'Iterator.prototype.includes');
      const skippedElements = arguments[1];
      let toSkip = 0;
      if (skippedElements !== undefined) {
        const valid =
          typeof skippedElements === 'number' &&
          (skippedElements === Infinity || skippedElements === -Infinity || isInteger(skippedElements));
        if (!valid) closeThrow(O, new TypeErrorCtor('skippedElements must be an integral number'));
        if (skippedElements < 0) closeThrow(O, new RangeErrorCtor('skippedElements must not be negative'));
        if (skippedElements !== Infinity && skippedElements > MAX_SAFE) {
          closeThrow(O, new RangeErrorCtor('skippedElements is too large'));
        }
        toSkip = skippedElements;
      }
      const rec = directRecord(O);
      let skipped = 0;
      for (;;) {
        const v = stepValue(rec);
        if (v === DONE) return false;
        if (skipped < toSkip) {
          skipped++;
        } else if (v === searchElement || (v !== v && searchElement !== searchElement)) {
          closeNormal(O);
          return true;
        }
      }
    },

    chunks(chunkSize) {
      const O = requireObject(this, 'Iterator.prototype.chunks');
      const size = validateSize(O, chunkSize);
      const rec = directRecord(O);
      let buffer = [];
      function step() {
        for (;;) {
          const v = stepValue(rec);
          if (v === DONE) {
            if (buffer.length > 0) {
              const last = buffer;
              buffer = [];
              return last;
            }
            return DONE;
          }
          apply(arrayPush, buffer, [v]);
          if (buffer.length === size) {
            const full = buffer;
            buffer = [];
            return full;
          }
        }
      }
      return natives.helper(step, () => closeNormal(O), DONE);
    },

    windows(windowSize) {
      const O = requireObject(this, 'Iterator.prototype.windows');
      const size = validateSize(O, windowSize);
      let undersized = arguments[1];
      if (undersized === undefined) undersized = 'only-full';
      if (undersized !== 'only-full' && undersized !== 'allow-partial') {
        closeThrow(O, new TypeErrorCtor('undersized must be "only-full" or "allow-partial"'));
      }
      const rec = directRecord(O);
      const buffer = [];
      function step() {
        for (;;) {
          const v = stepValue(rec);
          if (v === DONE) {
            if (undersized === 'allow-partial' && buffer.length > 0 && buffer.length < size) {
              const partial = apply(arraySlice, buffer, []);
              buffer.length = 0;
              return partial;
            }
            return DONE;
          }
          if (buffer.length === size) apply(arrayShift, buffer, []);
          apply(arrayPush, buffer, [v]);
          if (buffer.length === size) return apply(arraySlice, buffer, []);
        }
      }
      return natives.helper(step, () => closeNormal(O), DONE);
    },

    join(separator) {
      const O = requireObject(this, 'Iterator.prototype.join');
      let sep = ',';
      if (separator !== undefined) {
        try {
          sep = `${separator}`;
        } catch (e) {
          closeThrow(O, e);
        }
      }
      const rec = directRecord(O);
      const parts = [];
      for (;;) {
        const v = stepValue(rec);
        if (v === DONE) break;
        if (v === undefined || v === null) {
          apply(arrayPush, parts, ['']);
        } else {
          try {
            apply(arrayPush, parts, [`${v}`]);
          } catch (e) {
            closeThrow(O, e);
          }
        }
      }
      return apply(arrayJoin, parts, [sep]);
    },

    [disposeSymbol]() {
      const method = getMethod(this, 'return');
      if (method !== undefined) apply(method, this, []);
    },
  };

  install(Iterator, statics, false);
  install(Iterator.prototype, methods, false);
})
