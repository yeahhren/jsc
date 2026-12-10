(function () {
  'use strict';
  const methods = {
    forEach(callbackfn, thisArg) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(callbackfn)) __ov_throwTypeError('callback is not a function');
      let k = 0;
      if (__ov_cbArity(callbackfn, 3) === 1) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_forEachFrom(O, len, callbackfn, thisArg, k);
          __ov_call(callbackfn, thisArg, v);
          k = k + 1;
        }
        return void 0;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_forEachFrom(O, len, callbackfn, thisArg, k);
        __ov_call(callbackfn, thisArg, v, k, O);
        k = k + 1;
      }
      return void 0;
    },
    map(callbackfn, thisArg) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(callbackfn)) __ov_throwTypeError('callback is not a function');
      const A = __ov_speciesCreate(O, len);
      let k = 0;
      if (__ov_cbArity(callbackfn, 3) === 1) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_mapFrom(O, len, callbackfn, thisArg, A, k);
          __ov_createDataProp(A, k, __ov_call(callbackfn, thisArg, v));
          k = k + 1;
        }
        return A;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_mapFrom(O, len, callbackfn, thisArg, A, k);
        __ov_createDataProp(A, k, __ov_call(callbackfn, thisArg, v, k, O));
        k = k + 1;
      }
      return A;
    },
    filter(callbackfn, thisArg) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(callbackfn)) __ov_throwTypeError('callback is not a function');
      const A = __ov_speciesCreate(O, 0);
      let k = 0;
      let to = 0;
      if (__ov_cbArity(callbackfn, 3) === 1) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_filterFrom(O, len, callbackfn, thisArg, A, k, to);
          if (__ov_call(callbackfn, thisArg, v)) {
            __ov_createDataProp(A, to, v);
            to = to + 1;
          }
          k = k + 1;
        }
        return A;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_filterFrom(O, len, callbackfn, thisArg, A, k, to);
        if (__ov_call(callbackfn, thisArg, v, k, O)) {
          __ov_createDataProp(A, to, v);
          to = to + 1;
        }
        k = k + 1;
      }
      return A;
    },
    some(callbackfn, thisArg) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(callbackfn)) __ov_throwTypeError('callback is not a function');
      let k = 0;
      if (__ov_cbArity(callbackfn, 3) === 1) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_someFrom(O, len, callbackfn, thisArg, k, true);
          if (__ov_call(callbackfn, thisArg, v)) return true;
          k = k + 1;
        }
        return false;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_someFrom(O, len, callbackfn, thisArg, k, true);
        if (__ov_call(callbackfn, thisArg, v, k, O)) return true;
        k = k + 1;
      }
      return false;
    },
    every(callbackfn, thisArg) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(callbackfn)) __ov_throwTypeError('callback is not a function');
      let k = 0;
      if (__ov_cbArity(callbackfn, 3) === 1) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_someFrom(O, len, callbackfn, thisArg, k, false);
          if (!__ov_call(callbackfn, thisArg, v)) return false;
          k = k + 1;
        }
        return true;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_someFrom(O, len, callbackfn, thisArg, k, false);
        if (!__ov_call(callbackfn, thisArg, v, k, O)) return false;
        k = k + 1;
      }
      return true;
    },
    find(predicate, thisArg) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(predicate)) __ov_throwTypeError('callback is not a function');
      let k = 0;
      if (__ov_cbArity(predicate, 3) === 1) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_findFrom(O, len, predicate, thisArg, k, false);
          if (__ov_call(predicate, thisArg, v)) return v;
          k = k + 1;
        }
        return void 0;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_findFrom(O, len, predicate, thisArg, k, false);
        if (__ov_call(predicate, thisArg, v, k, O)) return v;
        k = k + 1;
      }
      return void 0;
    },
    findIndex(predicate, thisArg) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(predicate)) __ov_throwTypeError('callback is not a function');
      let k = 0;
      if (__ov_cbArity(predicate, 3) === 1) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_findFrom(O, len, predicate, thisArg, k, true);
          if (__ov_call(predicate, thisArg, v)) return k;
          k = k + 1;
        }
        return -1;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_findFrom(O, len, predicate, thisArg, k, true);
        if (__ov_call(predicate, thisArg, v, k, O)) return k;
        k = k + 1;
      }
      return -1;
    },
    reduce(callbackfn, initialValue) {
      var v;
      const O = __ov_toObject(this);
      const len = __ov_lengthOf(O);
      if (!__ov_isCallable(callbackfn)) __ov_throwTypeError('callback is not a function');
      let k = 0;
      let acc = initialValue;
      if (__ov_argc() < 2) {
        const first = __ov_reduceStart(O, len);
        acc = __ov_denseGet(first, 0);
        k = __ov_denseGet(first, 1);
      }
      if (__ov_cbArity(callbackfn, 4) === 2) {
        while (k < len) {
          v = __ov_denseRead(O, k);
          if (__ov_isEmpty(v)) return __ov_reduceFrom(O, len, callbackfn, acc, k);
          acc = __ov_call(callbackfn, void 0, acc, v);
          k = k + 1;
        }
        return acc;
      }
      while (k < len) {
        v = __ov_denseRead(O, k);
        if (__ov_isEmpty(v)) return __ov_reduceFrom(O, len, callbackfn, acc, k);
        acc = __ov_call(callbackfn, void 0, acc, v, k, O);
        k = k + 1;
      }
      return acc;
    },
  };
  __ov_install(0, 'forEach', methods.forEach, 1);
  __ov_install(0, 'map', methods.map, 1);
  __ov_install(0, 'filter', methods.filter, 1);
  __ov_install(0, 'some', methods.some, 1);
  __ov_install(0, 'every', methods.every, 1);
  __ov_install(0, 'find', methods.find, 1);
  __ov_install(0, 'findIndex', methods.findIndex, 1);
  __ov_install(0, 'reduce', methods.reduce, 1);
})
