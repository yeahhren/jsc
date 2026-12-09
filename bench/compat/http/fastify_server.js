'use strict';
const path = require('path');

const port = Number(process.env.PORT) || 3000;
const modules = process.env.BENCH_NODE_MODULES || path.join(__dirname, '..', 'node_modules');
const fastify = require(path.join(modules, 'fastify'))({ logger: false });

fastify.get('/', async () => 'Hello, World!');

fastify.listen({ port, host: '127.0.0.1' }).then(
  () => {
    console.log('listening ' + port);
  },
  (err) => {
    console.error(err);
    process.exit(1);
  }
);
