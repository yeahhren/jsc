(function (lib) {
  'use strict';
  const { apply, install, RangeErrorCtor } = lib;
  const getTime = Date.prototype.getTime;
  const bigint = BigInt;
  const Instant = typeof Temporal === 'object' && Temporal !== null ? Temporal.Instant : undefined;
  if (typeof Instant !== 'function') return;

  const methods = {
    toTemporalInstant() {
      const time = apply(getTime, this, []);
      if (time !== time) throw new RangeErrorCtor('invalid time value');
      return new Instant(bigint(time) * 1000000n);
    },
  };
  install(Date.prototype, methods, false);
})
