import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import {runInNewContext} from 'node:vm';

const source = readFileSync(new URL('../assets/fetch.js', import.meta.url), 'utf8');

// Use the production runner with an in-memory response. There is no browser
// profile, network access or token acquisition in this fixture.
async function transfer(response, overrides = {}) {
  const requests = [];
  const resource = 'https://service.invalid';
  const run = runInNewContext(source, {
    localStorage: {length: 0}, document: {visibilityState: 'visible'},
    window: {__rustyTeamsTokens: {[resource + '||']: {
      scopes: [resource + '/test'], expires: Date.now() + 60000, token: 'fixture',
    }}},
    atob, btoa, TextDecoder, Uint8Array,
    fetch: async (url, options) => {
      requests.push(options);
      return response;
    },
  });
  const {results} = await run({
    resource, scope: 'test', marginMs: 0, concurrency: 1, maxBytes: 32,
    requests: [{url: 'https://storage.invalid/file', headers: {}, method: 'GET',
      anonymous: true, transferLimit: 3, binary: true, ...overrides}],
  });
  assert.equal(requests.length, 1);
  const [request] = requests;
  assert.equal(request.redirect, 'error');
  assert.equal(request.credentials, 'omit');
  assert.equal(request.referrerPolicy, 'no-referrer');
  assert.equal(request.headers.Authorization, undefined);
  return {request, result: results[0]};
}

test('a signed GET accepts the exact limit without credentials', async () => {
  const {result} = await transfer(new Response(Uint8Array.of(0, 1, 255)));
  assert.equal(result.status, 200);
  assert.equal(result.body.base64, 'AAH/');
});

test('a signed PUT sends raw bytes and bounds the JSON reply', async () => {
  const {result, request} = await transfer(new Response('{}', {status: 201}),
    {method: 'PUT', binary: false, bodyBase64: 'AAH/'});
  assert.deepEqual(request.body, Uint8Array.of(0, 1, 255));
  assert.equal(result.status, 201);
  assert.equal(JSON.stringify(result.body), '{}');
});

test('the first excess chunk cancels success and error bodies despite a short length header', async () => {
  for (const status of [200, 403]) {
    let cancelled = false;
    const stream = new ReadableStream({
      start(controller) {
        controller.enqueue(Uint8Array.of(1, 2));
        controller.enqueue(Uint8Array.of(3, 4));
      },
      cancel() { cancelled = true; },
    });
    const {result} = await transfer(new Response(stream, {status, headers: {'Content-Length': '1'}}));
    assert.equal(result.status, 413);
    assert.equal(result.body, null);
    assert.equal(cancelled, true);
  }
});
