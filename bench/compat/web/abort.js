'use strict';
const { add, run } = require('../lib');

function noop() {}

add('abort.new_controller', () => new AbortController());
add('abort.abort', () => {
  const c = new AbortController();
  c.abort();
  return c.signal.aborted;
});
add('abort.listener_abort', () => {
  const c = new AbortController();
  c.signal.addEventListener('abort', noop);
  c.abort();
});
add('abort.listener_once_remove', () => {
  const c = new AbortController();
  c.signal.addEventListener('abort', noop, { once: true });
  c.signal.removeEventListener('abort', noop);
});
add('abort.signal_abort_static', () => AbortSignal.abort());
add('abort.throwIfAborted', () => {
  const s = AbortSignal.abort();
  try {
    s.throwIfAborted();
  } catch (e) {
    return e.name;
  }
});
add('abort.signal_any', () => AbortSignal.any([new AbortController().signal, new AbortController().signal]));
add('abort.new_eventtarget_dispatch', () => {
  const t = new EventTarget();
  t.addEventListener('x', noop);
  return t.dispatchEvent(new Event('x'));
});

run();
