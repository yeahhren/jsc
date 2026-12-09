'use strict';
const { add, addAsync, run, makeObject } = require('../lib');

const obj = makeObject();
const jsonText = JSON.stringify(obj);
const small = '{"hello":"world","n":42}';
const hdrInit = { 'content-type': 'application/json', 'x-request-id': 'abc123', accept: '*/*', 'user-agent': 'bench' };
const headers = new Headers(hdrInit);
const req = new Request('http://localhost:3000/api/items?x=1', { method: 'POST', body: small, headers: hdrInit });

add('fetch.Headers_new_object', () => new Headers(hdrInit));
add('fetch.Headers_new_pairs', () => new Headers([['a', '1'], ['b', '2'], ['c', '3']]));
add('fetch.Headers_get', () => headers.get('Content-Type'));
add('fetch.Headers_set', (i) => headers.set('x-count', String(i & 255)));
add('fetch.Headers_append_delete', () => {
  headers.append('x-tmp', 'v');
  headers.delete('x-tmp');
});
add('fetch.Headers_iterate', () => {
  let n = 0;
  for (const [k, v] of headers) n += k.length + v.length;
  return n;
});
add('fetch.Request_new_get', () => new Request('http://localhost:3000/api/items?x=1'));
add('fetch.Request_new_post_body', () => new Request('http://localhost:3000/api', { method: 'POST', body: small, headers: hdrInit }));
add('fetch.Request_clone', () => req.clone());
add('fetch.Response_new_string', () => new Response('hello world'));
add('fetch.Response_new_init', () => new Response(small, { status: 201, headers: { 'content-type': 'application/json' } }));
add('fetch.Response_json_static', () => Response.json({ ok: true, n: 1 }));
add('fetch.Response_clone', () => new Response('hello world').clone());
addAsync('fetch.Response_text_small', () => new Response('hello world').text());
addAsync('fetch.Response_json_small', () => new Response(small).json());
addAsync('fetch.Response_json_10k', () => new Response(jsonText).json());
addAsync('fetch.Response_text_10k', () => new Response(jsonText).text());
addAsync('fetch.Response_arrayBuffer_10k', () => new Response(jsonText).arrayBuffer());
addAsync('fetch.Request_json_small', () => new Request('http://x/', { method: 'POST', body: small }).json());

run();
