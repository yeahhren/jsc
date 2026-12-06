(function (lib) {
  'use strict';
  const { apply, defineProperty, install, constant, hidden, TypeErrorCtor, isObject, ObjectCtor } = lib;
  const ReferenceErrorCtor = ReferenceError;
  const SuppressedErrorCtor = SuppressedError;
  const PromiseCtor = lib.PromiseCtor;
  const disposeSymbol = Symbol.dispose;
  const asyncDisposeSymbol = Symbol.asyncDispose;
  const toStringTagSymbol = Symbol.toStringTag;
  const create = Object.create;
  const weakMapGet = WeakMap.prototype.get;
  const weakMapSet = WeakMap.prototype.set;
  const weakMapHas = WeakMap.prototype.has;
  function stateOf(states, value, name) {
    if (!isObject(value) || !apply(weakMapHas, states, [value])) {
      throw new TypeErrorCtor(name + ' called on incompatible receiver');
    }
    return apply(weakMapGet, states, [value]);
  }

  function prototypeFor(newTarget, key, fallback) {
    return lib.natives.protoFor(newTarget, key, fallback);
  }

  function disposeMethod(value, async) {
    if (async) {
      const method = value[asyncDisposeSymbol];
      if (method !== undefined && method !== null) {
        if (typeof method !== 'function') throw new TypeErrorCtor('dispose method is not callable');
        return method;
      }
    }
    const method = value[disposeSymbol];
    if (method === undefined || method === null || typeof method !== 'function') {
      throw new TypeErrorCtor('value is not disposable');
    }
    if (!async) return method;
    return function () {
      apply(method, this, []);
      return undefined;
    };
  }

  function combine(previous, hasPrevious, error) {
    return hasPrevious ? new SuppressedErrorCtor(error, previous) : error;
  }

  function disposeSync(state) {
    state.disposed = true;
    let hasError = false;
    let error;
    const resources = state.resources;
    state.resources = [];
    for (let i = resources.length - 1; i >= 0; i -= 1) {
      const r = resources[i];
      try {
        apply(r.method, r.value, []);
      } catch (e) {
        error = combine(error, hasError, e);
        hasError = true;
      }
    }
    if (hasError) throw error;
  }

  async function disposeAsyncState(state) {
    state.disposed = true;
    let hasError = false;
    let error;
    const resources = state.resources;
    state.resources = [];
    for (let i = resources.length - 1; i >= 0; i -= 1) {
      const r = resources[i];
      try {
        await apply(r.method, r.value, []);
      } catch (e) {
        error = combine(error, hasError, e);
        hasError = true;
      }
    }
    if (hasError) throw error;
  }

  function defineStack(name, async) {
    const proto = {};
    const states = new WeakMap();
    const key = async ? asyncDisposeSymbol : disposeSymbol;
    lib.natives.register(name + '.prototype', proto);
    const ctor = function () {
      if (new.target === undefined) throw new TypeErrorCtor('Constructor ' + name + ' requires new');
      const object = create(prototypeFor(new.target, name + '.prototype', proto));
      apply(weakMapSet, states, [object, { disposed: false, resources: [], async }]);
      return object;
    };
    defineProperty(ctor, 'name', { value: name, configurable: true });
    defineProperty(ctor, 'length', { value: 0, configurable: true });
    return { proto, ctor, key, states };
  }

  function addMethods(def, async) {
    const { proto, states } = def;
    const label = async ? 'AsyncDisposableStack' : 'DisposableStack';
    const methods = {
      use(value) {
        const state = stateOf(def.states, this, label + '.prototype.use');
        if (state.disposed) throw new ReferenceErrorCtor('stack is already disposed');
        if (value === null || value === undefined) {
          if (async) state.needsAwait = true;
          return value;
        }
        if (!isObject(value)) throw new TypeErrorCtor('value must be an object');
        state.resources.push({ value, method: disposeMethod(value, async) });
        return value;
      },
      adopt(value, onDispose) {
        const state = stateOf(def.states, this, label + '.prototype.adopt');
        if (state.disposed) throw new ReferenceErrorCtor('stack is already disposed');
        if (typeof onDispose !== 'function') throw new TypeErrorCtor('onDispose is not callable');
        state.resources.push({
          value: undefined,
          method() {
            return apply(onDispose, undefined, [value]);
          },
        });
        return value;
      },
      defer(onDispose) {
        const state = stateOf(def.states, this, label + '.prototype.defer');
        if (state.disposed) throw new ReferenceErrorCtor('stack is already disposed');
        if (typeof onDispose !== 'function') throw new TypeErrorCtor('onDispose is not callable');
        state.resources.push({
          value: undefined,
          method() {
            return apply(onDispose, undefined, []);
          },
        });
        return undefined;
      },
      move() {
        const state = stateOf(def.states, this, label + '.prototype.move');
        if (state.disposed) throw new ReferenceErrorCtor('stack is already disposed');
        const object = create(proto);
        apply(weakMapSet, states, [object, { disposed: false, resources: state.resources, async }]);
        state.resources = [];
        state.disposed = true;
        return object;
      },
      get disposed() {
        return stateOf(def.states, this, label + '.prototype.disposed').disposed;
      },
    };
    install(proto, methods);
    return methods;
  }

  const sync = defineStack('DisposableStack', false);
  addMethods(sync, false);
  install(sync.proto, {
    dispose() {
      const state = stateOf(sync.states, this, 'DisposableStack.prototype.dispose');
      if (state.disposed) return undefined;
      disposeSync(state);
      return undefined;
    },
  });
  hidden(sync.proto, disposeSymbol, sync.proto.dispose);
  defineProperty(sync.proto, toStringTagSymbol, { value: 'DisposableStack', configurable: true });
  defineProperty(sync.ctor, 'prototype', { value: sync.proto, writable: false, enumerable: false, configurable: false });
  hidden(sync.proto, 'constructor', sync.ctor);
  hidden(globalThis, 'DisposableStack', sync.ctor);

  const asyncDef = defineStack('AsyncDisposableStack', true);
  addMethods(asyncDef, true);
  install(asyncDef.proto, {
    disposeAsync() {
      let state;
      try {
        state = stateOf(asyncDef.states, this, 'AsyncDisposableStack.prototype.disposeAsync');
      } catch (e) {
        return PromiseCtor.reject(e);
      }
      if (state.disposed) return PromiseCtor.resolve(undefined);
      if (state.resources.length === 0) {
        state.disposed = true;
        if (state.needsAwait) return (async () => { await undefined; })();
        return PromiseCtor.resolve(undefined);
      }
      return disposeAsyncState(state);
    },
  });
  hidden(asyncDef.proto, asyncDisposeSymbol, asyncDef.proto.disposeAsync);
  defineProperty(asyncDef.proto, toStringTagSymbol, { value: 'AsyncDisposableStack', configurable: true });
  defineProperty(asyncDef.ctor, 'prototype', {
    value: asyncDef.proto,
    writable: false,
    enumerable: false,
    configurable: false,
  });
  hidden(asyncDef.proto, 'constructor', asyncDef.ctor);
  hidden(globalThis, 'AsyncDisposableStack', asyncDef.ctor);

  function disposeList(list, hasError, error) {
    let thrown = false;
    for (let i = list.length - 3; i >= 0; i -= 3) {
      try {
        const kind = list[i + 2];
        if (kind !== 3) apply(list[i + 1], list[i], []);
      } catch (e) {
        error = hasError ? new SuppressedErrorCtor(e, error) : e;
        hasError = true;
        thrown = true;
      }
    }
    if (thrown) throw error;
    return undefined;
  }

  async function disposeListAsync(list, hasError, error) {
    let thrown = false;
    for (let i = list.length - 3; i >= 0; i -= 3) {
      try {
        const kind = list[i + 2];
        if (kind === 3) {
          await undefined;
        } else {
          const result = apply(list[i + 1], list[i], []);
          if (kind !== 0) await result;
        }
      } catch (e) {
        error = hasError ? new SuppressedErrorCtor(e, error) : e;
        hasError = true;
        thrown = true;
      }
    }
    if (thrown) throw error;
    return undefined;
  }

  const promiseResolve = PromiseCtor.resolve;
  const promiseThen = PromiseCtor.prototype.then;
  const asyncIteratorPrototype = ObjectCtor.getPrototypeOf(ObjectCtor.getPrototypeOf(async function* () {}).prototype);
  const asyncIteratorMethods = {
    [asyncDisposeSymbol]() {
      const capability = lib.newCapability(PromiseCtor);
      try {
        const method = lib.getMethod(this, 'return');
        if (method === undefined) {
          capability.resolve(undefined);
        } else {
          const result = apply(method, this, []);
          const wrapped = apply(promiseResolve, PromiseCtor, [result]);
          capability.resolve(apply(promiseThen, wrapped, [() => undefined]));
        }
      } catch (e) {
        capability.reject(e);
      }
      return capability.promise;
    },
  };
  install(asyncIteratorPrototype, asyncIteratorMethods, false);

  lib.natives.register('DisposeSync', disposeList);
  lib.natives.register('DisposeAsync', disposeListAsync);
})
