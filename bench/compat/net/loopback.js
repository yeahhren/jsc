'use strict';
const { addBatch, run } = require('../lib');
const net = require('net');

const payload = Buffer.alloc(64, 97);
const chunk = Buffer.alloc(16 * 1024, 98);
let state;

function setup() {
  if (state) return state;
  state = new Promise((resolve, reject) => {
    const server = net.createServer((sock) => {
      sock.setNoDelay(true);
      let seen = 0;
      sock.on('data', (d) => {
        if (d[0] === 97) {
          sock.write(d);
          return;
        }
        seen += d.length;
        if (seen >= 1024 * 1024) {
          seen = 0;
          sock.write(Buffer.from([0x2a]));
        }
      });
      sock.on('error', () => {});
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const client = net.connect(server.address().port, '127.0.0.1', () => {
        client.setNoDelay(true);
        resolve({ server, client });
      });
      client.on('error', reject);
    });
  });
  return state;
}

function waitData(client, bytes) {
  return new Promise((resolve) => {
    let got = 0;
    const onData = (d) => {
      got += d.length;
      if (got >= bytes) {
        client.removeListener('data', onData);
        resolve();
      }
    };
    client.on('data', onData);
  });
}

addBatch('net.loopback_pingpong_64b', async (n) => {
  const { client } = await setup();
  for (let i = 0; i < n; i++) {
    const p = waitData(client, 64);
    client.write(payload);
    await p;
  }
});

addBatch('net.loopback_transfer_1mb', async (n) => {
  const { client } = await setup();
  for (let i = 0; i < n; i++) {
    const p = waitData(client, 1);
    for (let k = 0; k < 64; k++) client.write(chunk);
    await p;
  }
});

addBatch('net.loopback_connect_close', async (n) => {
  const { server } = await setup();
  const port = server.address().port;
  for (let i = 0; i < n; i++) {
    await new Promise((resolve, reject) => {
      const c = net.connect(port, '127.0.0.1', () => c.end());
      c.on('close', resolve);
      c.on('error', reject);
    });
  }
});

run(async () => {
  if (!state) return;
  const { server, client } = await state;
  client.destroy();
  server.close();
});
