// Run with node --test. The worker runs in a VM with a synthetic socket and
// registrar. No browser, real credentials or network calls are involved.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync(new URL('../assets/trouter.js', import.meta.url), 'utf8')
  .replace('const LISTEN_ONLY = false;', 'const LISTEN_ONLY = true;');

async function observer(t, beforeReady) {
  const calls = [];
  const sent = [];
  const window = {};
  window.top = window;
  let socket;
  class Socket {
    readyState = 1;
    constructor() { socket = this; }
    send(frame) { sent.push(frame); }
    close() { this.readyState = 3; this.onclose(); }
  }
  let nextId = 0;
  const install = () => runInNewContext(script, {
    window, WebSocket: Socket,
    location: {origin: 'https://teams.example.invalid'},
    crypto: {randomUUID: () => 'synthetic-' + ++nextId},
    setInterval, clearInterval, setTimeout, clearTimeout,
    sessionStorage: {getItem() {}, setItem() {}, removeItem() {}},
    fetch: async (_url, req) => {
      calls.push({method: req.method, body: req.body && JSON.parse(req.body)});
      return {ok: true, status: 200};
    },
  });
  install();
  const api = window.__chatsvcTrouter;
  t.after(() => api.shutdown());
  api.ensure({host: 'example.invalid', token: 'synthetic', activity: 'active'});
  const wire = (type, data) => socket.onmessage({data: type + ':::' + JSON.stringify(data)});
  if (beforeReady) await beforeReady({api, wire, sent});
  wire(5, {name: 'trouter.connected', args: [{surl: 'synthetic'}]});
  const ready = await api.takeChanges();
  assert.equal(ready.length, 1);
  assert.equal(ready[0].kind, 'connected');
  function push(resource, resourceType = 'MessageUpdate', path = 'messaging') {
    wire(3, {id: 1, url: path, body: JSON.stringify({resource, resourceType})});
  }
  return {api, calls, sent, socket, push, wire, install, window};
}

test('only message identifiers pass, without presence, calls or message contents', async (t) => {
  const {api, calls, sent, socket, push} = await observer(t);
  const channel = '19:demo@thread.tacv2';
  const base = {id: 'reply', conversationLink: '/conversations/' + encodeURIComponent(channel + ';messageid=post'),
    messagetype: 'Text', content: 'must stay in tab', imdisplayname: 'private'};
  api.setActivity('active');
  api.resendActivity();
  push({...base, messagetype: 'Control/Typing'}, 'NewMessage');
  push(base, 'NewMessage', 'unifiedPresenceService');
  push(base, 'NewMessage', 'callAgent/demo');
  push({...base, version: 1}, 'NewMessage');
  push({...base, version: 2, properties: {edittime: 2}});
  push({...base, version: 3, properties: {edittime: 2, emotions: []}});
  push({...base, version: 4, properties: {deletetime: 4}});
  push({id: 'notice', version: 5, to: '48:notifications', properties: {
    activity: JSON.stringify({activityType: 'mention', sourceThreadId: channel, sourceReplyChainId: 'post',
      sourceMessageId: 'reply', messagePreview: 'private'})}});
  const batch = JSON.parse(JSON.stringify(await api.takeChanges()));
  assert.deepEqual(batch.map((e) => e.change.kind),
    ['new_message','message_updated','reaction_changed','message_deleted','activity']);
  assert.ok(batch.every((e) => e.change.rootId === 'post'));
  assert.equal(batch[0].conversationId, channel);
  assert.equal(batch[4].change.sourceId, channel);
  assert.equal(batch[4].change.sourceMessageId, 'reply');
  assert.doesNotMatch(JSON.stringify(batch), /must stay|private|synthetic/);
  assert.doesNotMatch(JSON.stringify(sent), /user\.activity|Typing/);
  await api.stop();
  assert.equal(socket.readyState, 3);
  assert.deepEqual(calls.map((r) => r.method), ['POST','DELETE']);
  assert.equal(calls[0].body.clientDescription.appId, 'TeamsCDLWebWorker');
});

test('a pending read wakes on delivery, overflow and service loss signal a gap', async (t) => {
  const {api, push, wire} = await observer(t);
  const next = api.takeChanges();
  push({id: '1', version: 1, to: '48:notes'}, 'NewMessage');
  assert.equal((await next)[0].messageId, '1');
  for (let n = 0; n <= 200; n++) push({id: String(n), version: n + 2, to: '48:notes'});
  const overflow = await api.takeChanges();
  assert.equal(overflow[0].kind, 'message_loss');
  assert.equal(overflow[0].detail, 'observer_overflow');
  assert.equal(overflow[1].messageId, '200');
  wire(5, {name: 'trouter.message_loss', args: [{}]});
  const [loss] = await api.takeChanges();
  assert.equal(loss.kind, 'message_loss');
  assert.equal(loss.detail, 'service_message_loss');
  await api.stop();
});

test('loss before registration is acknowledged without copying service tags to the observer', async (t) => {
  const {api} = await observer(t, async ({api, wire, sent}) => {
    wire(5, {name: 'trouter.message_loss', args: [{droppedIndicators: [{tag: 'private'}]}]});
    const batch = await api.takeChanges();
    assert.equal(batch.length, 1);
    assert.equal(batch[0].kind, 'message_loss');
    assert.equal(batch[0].detail, 'service_loss_before_ready');
    assert.doesNotMatch(JSON.stringify(batch), /private/);
    assert.ok(sent.some((frame) => frame.includes('trouter.processed_message_loss')));
  });
  await api.stop();
});

test('unresolved conversations cannot turn into general Activity events', async (t) => {
  const {api, push} = await observer(t);
  const notify = (id, fields) => push({id, version: 44, to: '48:notifications',
    properties: {activity: {activityType: 'msGraph', ...fields}}});
  notify('missing', {sourceMessageId: 'message'});
  notify('reply', {sourceReplyChainId: 'parent'});
  notify('chat', {sourceThreadType: 'chat'});
  notify('meeting', {customTapAction: '19%3Ameeting_demo%40thread.v2'});
  notify('general', {});
  const batch = await api.takeChanges();
  assert.equal(batch.length, 1);
  assert.equal(batch[0].messageId, 'general');
  assert.equal(batch[0].change.general, true);
  await api.stop();
});

test('a new grant cannot inherit an abandoned socket or queue', async (t) => {
  const {api, calls, socket, push, wire, install, window} = await observer(t);
  push({id: 'stale', version: 1, to: '48:notes'}, 'NewMessage');
  install();
  const next = window.__chatsvcTrouter;
  t.after(() => next.shutdown());
  assert.notEqual(api, next);
  assert.equal(socket.readyState, 3);
  assert.equal((await api.takeChanges()).length, 0);
  next.ensure({host: 'example.invalid', token: 'synthetic'});
  wire(5, {name: 'trouter.connected', args: [{surl: 'synthetic'}]});
  const ready = await next.takeChanges();
  assert.equal(ready.length, 1);
  assert.equal(ready[0].kind, 'connected');
  assert.deepEqual(calls.map((r) => r.method), ['POST', 'DELETE', 'POST']);
  assert.notEqual(calls[0].body.registrationId, calls[2].body.registrationId);
  await next.stop();
});
