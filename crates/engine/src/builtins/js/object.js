(function (lib) {
  'use strict';
  const { install, isObject, createDataProperty, TypeErrorCtor } = lib;
  const defineProperty = Object.defineProperty;
  const getOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
  const getPrototypeOf = Object.getPrototypeOf;
  const toObject = (value) => {
    if (value === undefined || value === null) throw new TypeErrorCtor('Object.prototype method called on null or undefined');
    return Object(value);
  };
  const toKey = (value) => (typeof value === 'symbol' ? value : String(value));

  function define(object, key, fn, kind) {
    if (typeof fn !== 'function') throw new TypeErrorCtor('accessor must be a function');
    const descriptor = { enumerable: true, configurable: true };
    descriptor[kind] = fn;
    defineProperty(object, toKey(key), descriptor);
  }

  function lookup(start, key, kind) {
    let object = start;
    const property = toKey(key);
    while (object !== null) {
      const descriptor = getOwnPropertyDescriptor(object, property);
      if (descriptor !== undefined) return descriptor[kind];
      object = getPrototypeOf(object);
    }
    return undefined;
  }

  const methods = {
    __defineGetter__(key, fn) {
      define(toObject(this), key, fn, 'get');
    },
    __defineSetter__(key, fn) {
      define(toObject(this), key, fn, 'set');
    },
    __lookupGetter__(key) {
      return lookup(toObject(this), key, 'get');
    },
    __lookupSetter__(key) {
      return lookup(toObject(this), key, 'set');
    },
  };
  install(Object.prototype, methods, false);

  const statics = {
    fromEntries(iterable) {
      if (iterable === undefined || iterable === null) throw new TypeErrorCtor('object is not iterable');
      const result = {};
      for (const entry of iterable) {
        if (!isObject(entry)) throw new TypeErrorCtor('iterator value is not an entry object');
        const key = entry[0];
        const value = entry[1];
        createDataProperty(result, key, value);
      }
      return result;
    },

    groupBy(items, callback) {
      if (items === undefined || items === null) throw new TypeErrorCtor('groupBy called on null or undefined');
      if (typeof callback !== 'function') throw new TypeErrorCtor('callback is not a function');
      const groups = Object.create(null);
      let index = 0;
      for (const value of items) {
        const key = callback(value, index++);
        const property = typeof key === 'symbol' ? key : `${key}`;
        if (property in groups) groups[property].push(value);
        else createDataProperty(groups, property, [value]);
      }
      return groups;
    },
  };
  install(Object, statics, false);
})
