'use strict';
const { addBatch, run } = require('../lib');
const http = require('http');

let state;

function setup() {
  if (state) return state;
  state = new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      res.writeHead(200, { 'Content-Type': 'text/plain' });
      res.end('Hello, World!');
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const agent = new http.Agent({ keepAlive: true, maxSockets: 16 });
      resolve({ server, agent, port: server.address().port });
    });
  });
  return state;
}

function get(agent, port) {
  return new Promise((resolve, reject) => {
    const req = http.request({ host: '127.0.0.1', port, path: '/', method: 'GET', agent }, (res) => {
      let n = 0;
      res.on('data', (d) => {
        n += d.length;
      });
      res.on('end', () => resolve(n));
      res.on('error', reject);
    });
    req.on('error', reject);
    req.end();
  });
}

addBatch('http.loopback_hello_sequential', async (n) => {
  const { agent, port } = await setup();
  for (let i = 0; i < n; i++) await get(agent, port);
});

addBatch('http.loopback_hello_concurrent_16', async (n) => {
  const { agent, port } = await setup();
  const rounds = Math.ceil(n / 16);
  for (let r = 0; r < rounds; r++) {
    const ps = [];
    for (let k = 0; k < 16; k++) ps.push(get(agent, port));
    await Promise.all(ps);
  }
});

run(async () => {
  if (!state) return;
  const { server, agent } = await state;
  agent.destroy();
  server.close();
});
