(function (lib) {
  'use strict';
  const { apply, ownKeys, TypeErrorCtor, PromiseCtor, ObjectCtor, isObject, install, newCapability, createDataProperty } = lib;
  const getOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
  const create = Object.create;
  const getPrototypeOf = Object.getPrototypeOf;

  function promiseResolveLookup(C) {
    const resolve = C.resolve;
    if (typeof resolve !== 'function') throw new TypeErrorCtor('Promise resolve is not callable');
    return resolve;
  }

  function combineKeyed(C, promises, settled) {
    const cap = newCapability(C);
    let promiseResolve;
    try {
      promiseResolve = promiseResolveLookup(C);
    } catch (e) {
      apply(cap.reject, undefined, [e]);
      return cap.promise;
    }
    try {
      if (!isObject(promises)) throw new TypeErrorCtor('argument must be an object');
      const keys = ownKeys(promises);
      const result = create(null);
      const entries = [];
      for (const key of keys) {
        const desc = getOwnPropertyDescriptor(promises, key);
        if (desc !== undefined && desc.enumerable) entries.push(key);
      }
      let remaining = 1;
      const finish = () => {
        remaining -= 1;
        if (remaining === 0) apply(cap.resolve, undefined, [result]);
      };
      let index = 0;
      for (const key of entries) {
        const value = promises[key];
        createDataProperty(result, key, undefined);
        const next = apply(promiseResolve, C, [value]);
        remaining += 1;
        const state = { done: false };
        const onFulfilled = fulfilledHandler(state, result, key, settled, finish);
        const onRejected = settled ? rejectedHandler(state, result, key, finish) : cap.reject;
        next.then(onFulfilled, onRejected);
        index += 1;
      }
      finish();
    } catch (e) {
      apply(cap.reject, undefined, [e]);
    }
    return cap.promise;
  }

  function fulfilledHandler(state, result, key, settled, finish) {
    return (v) => {
      if (state.done) return undefined;
      state.done = true;
      createDataProperty(result, key, settled ? makeSettled('fulfilled', 'value', v) : v);
      finish();
      return undefined;
    };
  }

  function rejectedHandler(state, result, key, finish) {
    return (e) => {
      if (state.done) return undefined;
      state.done = true;
      createDataProperty(result, key, makeSettled('rejected', 'reason', e));
      finish();
      return undefined;
    };
  }

  function makeSettled(status, field, value) {
    const o = {};
    createDataProperty(o, 'status', status);
    createDataProperty(o, field, value);
    return o;
  }

  install(PromiseCtor, {
    allKeyed(promises) {
      return combineKeyed(this, promises, false);
    },
    allSettledKeyed(promises) {
      return combineKeyed(this, promises, true);
    },
    try(callback, ...args) {
      if (!isObject(this)) throw new TypeErrorCtor('Promise.try called on non-object');
      const cap = newCapability(this);
      let result;
      try {
        result = apply(callback, undefined, args);
      } catch (e) {
        apply(cap.reject, undefined, [e]);
        return cap.promise;
      }
      if (result instanceof PromiseCtor && result.constructor === this) return result;
      apply(cap.resolve, undefined, [result]);
      return cap.promise;
    },
  });
})
