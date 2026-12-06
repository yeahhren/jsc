(function (natives) {
  'use strict';
  const defineProperty = Object.defineProperty;
  const getOwnPropertyDescriptors = Object.getOwnPropertyDescriptors;
  const ownKeys = Reflect.ownKeys;
  const apply = Reflect.apply;
  const construct = Reflect.construct;
  const TypeErrorCtor = TypeError;
  const RangeErrorCtor = RangeError;
  const PromiseCtor = Promise;
  const ObjectCtor = Object;

  function isObject(v) {
    return (typeof v === 'object' && v !== null) || typeof v === 'function';
  }

  function install(target, source, enumerable) {
    const descriptors = getOwnPropertyDescriptors(source);
    for (const key of ownKeys(descriptors)) {
      const d = descriptors[key];
      d.enumerable = enumerable === true;
      if ('value' in d) d.writable = true;
      d.configurable = true;
      defineProperty(target, key, d);
    }
  }

  function constant(target, key, value) {
    defineProperty(target, key, { value, writable: false, enumerable: false, configurable: false });
  }

  function hidden(target, key, value) {
    defineProperty(target, key, { value, writable: true, enumerable: false, configurable: true });
  }

  function newCapability(C) {
    if (!natives.isConstructor(C)) throw new TypeErrorCtor('not a constructor');
    let resolve;
    let reject;
    let called = false;
    const promise = new C(function (a, b) {
      if (called) throw new TypeErrorCtor('capability executor already called');
      called = true;
      resolve = a;
      reject = b;
    });
    if (typeof resolve !== 'function' || typeof reject !== 'function') {
      throw new TypeErrorCtor('capability functions are not callable');
    }
    return { promise, resolve, reject };
  }

  function getMethod(value, key) {
    const method = value[key];
    if (method === undefined || method === null) return undefined;
    if (typeof method !== 'function') throw new TypeErrorCtor('method is not callable');
    return method;
  }

  function createDataProperty(target, key, value) {
    defineProperty(target, key, { value, writable: true, enumerable: true, configurable: true });
  }

  return {
    natives,
    defineProperty,
    ownKeys,
    apply,
    construct,
    TypeErrorCtor,
    RangeErrorCtor,
    PromiseCtor,
    ObjectCtor,
    isObject,
    install,
    constant,
    hidden,
    newCapability,
    getMethod,
    createDataProperty,
  };
})
