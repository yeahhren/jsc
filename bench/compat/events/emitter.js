'use strict';
const { add, run } = require('../lib');
const EventEmitter = require('events');

function noop() {}

function withListeners(n) {
  const ee = new EventEmitter();
  for (let i = 0; i < n; i++) ee.on('tick', noop);
  return ee;
}

const e0 = withListeners(0);
const e1 = withListeners(1);
const e5 = withListeners(5);
const eArgs = new EventEmitter();
let total = 0;
eArgs.on('data', (a, b, c) => {
  total += a + b + c;
});
const eOnce = new EventEmitter();

add('events.emit_0_listeners', () => e0.emit('tick', 1));
add('events.emit_1_listener', () => e1.emit('tick', 1));
add('events.emit_5_listeners', () => e5.emit('tick', 1));
add('events.emit_3_args', () => eArgs.emit('data', 1, 2, 3));
add('events.on_off', () => {
  e0.on('x', noop);
  e0.off('x', noop);
});
add('events.once_emit', () => {
  eOnce.once('x', noop);
  return eOnce.emit('x', 1);
});
add('events.new_emitter', () => new EventEmitter());
add('events.listenerCount', () => e5.listenerCount('tick'));
add('events.prependListener_remove', () => {
  e0.prependListener('y', noop);
  e0.removeAllListeners('y');
});

run();
