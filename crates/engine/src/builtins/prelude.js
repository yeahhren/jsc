(function (isConstructor, asyncFromSync) {
  'use strict';
  const apply = Reflect.apply;
  const defineProperty = Object.defineProperty;
  const asyncIteratorSymbol = Symbol.asyncIterator;
  const iteratorSymbol = Symbol.iterator;
  const ToObject = Object;
  const TypeErrorCtor = TypeError;
  const ArrayCtor = Array;

  function getMethod(value, key) {
    const method = value[key];
    if (method === undefined || method === null) return undefined;
    if (typeof method !== 'function') throw new TypeErrorCtor('method is not callable');
    return method;
  }

  function createDataProperty(target, key, value) {
    defineProperty(target, key, { value, writable: true, enumerable: true, configurable: true });
  }

  async function closeIterator(iterator) {
    try {
      const method = getMethod(iterator, 'return');
      if (method !== undefined) await apply(method, iterator, []);
    } catch (ignored) {}
  }

  const methods = {
    async fromAsync(asyncItems, mapfn = undefined, thisArg = undefined) {
      const C = this;
      const mapping = mapfn !== undefined;
      if (mapping && typeof mapfn !== 'function') throw new TypeErrorCtor('mapfn is not callable');
      const usingAsyncIterator = getMethod(asyncItems, asyncIteratorSymbol);
      const usingSyncIterator = usingAsyncIterator === undefined ? getMethod(asyncItems, iteratorSymbol) : undefined;
      if (usingAsyncIterator !== undefined || usingSyncIterator !== undefined) {
        const A = isConstructor(C) ? new C() : [];
        let iterator;
        if (usingAsyncIterator !== undefined) {
          iterator = apply(usingAsyncIterator, asyncItems, []);
          if (ToObject(iterator) !== iterator) throw new TypeErrorCtor('iterator is not an object');
        } else {
          const syncIterator = apply(usingSyncIterator, asyncItems, []);
          if (ToObject(syncIterator) !== syncIterator) throw new TypeErrorCtor('iterator is not an object');
          iterator = asyncFromSync(syncIterator);
        }
        const nextMethod = iterator.next;
        let k = 0;
        while (true) {
          const result = await apply(nextMethod, iterator, []);
          if (ToObject(result) !== result) throw new TypeErrorCtor('iterator result is not an object');
          if (result.done) {
            A.length = k;
            return A;
          }
          let mapped = result.value;
          try {
            if (mapping) mapped = await apply(mapfn, thisArg, [mapped, k]);
            createDataProperty(A, k, mapped);
          } catch (error) {
            await closeIterator(iterator);
            throw error;
          }
          k++;
        }
      }
      const arrayLike = ToObject(asyncItems);
      const len = arrayLike.length;
      const numeric = +len;
      const length = numeric > 0 ? Math.min(Math.floor(numeric), 9007199254740991) : 0;
      const A = isConstructor(C) ? new C(length) : new ArrayCtor(length);
      for (let k = 0; k < length; k++) {
        let value = await arrayLike[k];
        if (mapping) value = await apply(mapfn, thisArg, [value, k]);
        createDataProperty(A, k, value);
      }
      A.length = length;
      return A;
    },
  };
  return methods.fromAsync;
})
