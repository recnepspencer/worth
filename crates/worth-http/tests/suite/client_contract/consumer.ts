import {get_labels} from './awkward';
import {post_local, post_edit, live_flags, live_by_owner, media_file, post_change, type MediaAdapter} from './client';
import {get_board, live_board, live_regions, get_flags, get_owners, post_flags, type ActionAdapter, type RequestAdapter} from './client';

declare const process: {env: {BANK: string; REGIONS: string}};

function adapter(identity: string): RequestAdapter {
  return async (method, path) => {
    const headers = {Authorization: 'Bearer ' + identity, Connection: 'close'};
    const response = await fetch('http://' + process.env.BANK + path, {method, headers});
    return {status: response.status, body: await response.text(), etag: response.headers.get('etag')};
  };
}

function writer(identity: string): ActionAdapter {
  return async (method, path, body, supplied) => {
    const headers = {...supplied, Authorization: 'Bearer ' + identity, Connection: 'close'};
    const response = await fetch('http://' + process.env.BANK + path, {method, body, headers});
    return {status: response.status, body: await response.text()};
  };
}

async function run() {
  const request = adapter('verified');
  const [reset, delta, fresh] = JSON.parse(process.env.REGIONS);
  const held = live_regions.hold(() => {});
  held.receive(reset);
  held.receive(delta);
  const latest = live_regions.decode(fresh);
  if (!latest.ok || typeof latest.value === 'string' || !('Reset' in latest.value)) throw Error('reset');
  const currentGroups = latest.value.Reset;
  if (held.cursor !== currentGroups.cursor || held.page.length !== 2 ||
      held.page[0]?.key !== -(1n << 63n) || held.page.some((b, i) =>
        b.key !== currentGroups.page[i]?.key || b.sum !== currentGroups.page[i]?.sum))
    throw Error('group order');
  const board = await get_board(request);
  if (!board.ok || board.page[0]?.fields.balance !== 9223372036854775807n) throw Error('wide GET');
  const overflow = await get_board(async () => ({status: 200, etag: board.etag,
    body: '[{"id":"a","fields":{"region":0,"tax":null,"balance":9223372036854775808}}]'}));
  if (overflow.ok || overflow.kind !== 'decode') throw Error('wide overflow');
  const patch = live_board.decode('{"Delta":{"changes":[{"Update":{"id":"x","patch":{"balance":1}}}],"cursor":"c"}}');
  if (!patch.ok || typeof patch.value === 'string' || !('Delta' in patch.value)) throw Error('wide patch');
  const change = patch.value.Delta.changes[0];
  if (!change || !('Update' in change) || change.Update.patch.balance !== 1n) throw Error('wide patch');
  const page = await get_owners(request);
  if (!page.ok || page.page.length !== 1 || !/^".+"$/.test(page.etag)) throw Error('page');
  const row = page.page[0];
  if (!row) throw Error('missing');
  const owner: string | null = row.fields.owner;
  if (typeof owner !== 'string' || Object.keys(row.fields).join() !== 'owner') throw Error('owner');
  // @ts-expect-error region participates only in ordering
  if (row.fields.region !== undefined) throw Error('region');
  const hidden = await get_flags(request);
  if (!hidden.ok || hidden.page[0]?.fields.type !== null ||
      hidden.page[0]?.fields.class !== null) throw Error('nulls');
  const shown = await get_flags(adapter('staff'));
  if (!shown.ok || shown.page[0]?.fields.type !== true) throw Error('visible');
  const denied = await get_owners(adapter('unknown'));
  if (denied.ok || denied.kind !== 'problem' || denied.problem.status !== 401 ||
      denied.problem.code !== 'UNAUTHENTICATED' || denied.problem.retryable) throw Error('problem');
  for (const body of ['{', '[{"id":"id","fields":{"owner":1}}]', '[{"id":"id","fields":{}}]']) {
    const invalid = await get_owners(async () => ({status: 200, body, etag: page.etag}));
    if (invalid.ok || invalid.kind !== 'decode') throw Error('decode');
  }
  const write = writer('verified');
  // @ts-expect-error empty inputs have no extra properties
  if ((await post_local(write, {unexpected: true})).ok) throw Error('empty input validation');
  const empty = await post_local(write, {});
  if (!empty.ok || empty.outcome !== 'Executed' || Object.keys(empty.value).length) throw Error('empty');
  const unexpected = await post_local(async () => ({status: 200,
    body: '{"outcome":"Executed","result":{"unexpected":true}}'}), {});
  if (unexpected.ok || unexpected.kind !== 'decode') throw Error('empty output validation');
  const flag = {enabled: true, revision: 4294967295};
  const key = 'x"\\\n]; raise Exception() #';
  const labels = await get_labels(async () => ({status: 200, etag: page.etag,
    body: JSON.stringify([{id: 'a', fields: {[key]: true, mro: true, __init__: false, bool: -2147483648}}])}));
  if (!labels.ok || !labels.page[0]?.fields[key] || labels.page[0].fields.bool !== -2147483648) throw Error('awkward key');
  const edit = {...flag, detail: {mro: 'hello', note: undefined, count: undefined}};
  const edited = await post_edit(write, edit);
  if (!edited.ok || edited.outcome !== 'Executed' || edited.value.detail.mro !== 'hello' ||
      edited.value.detail.count !== 0 || edited.value.detail.note !== null) throw Error('nested');
  const never = async (): Promise<never> => { throw Error('unexpected request'); };
  // @ts-expect-error the new required field cannot be omitted
  if ((await post_edit(never, flag)).ok) throw Error('missing detail');
  // @ts-expect-error unconditional mount rejects If-Match
  if ((await post_edit(never, edit, {ifMatch: page.etag})).ok) throw Error('unconditional');
  for (const ifMatch of ['W/"weak"', 'bare', '"a"b"', '"line\n"', '*']) {
    if ((await post_flags(never, flag, {ifMatch})).ok) throw Error('invalid etag');
    if ((await get_flags(async () => ({status: 200, body: '[]', etag: ifMatch}))).ok) throw Error('weak tag');
  }
  const options = {idempotencyKey: 'flag', ifMatch: hidden.etag};
  const result = await post_flags(write, flag, options);
  if (!result.ok || result.outcome !== 'Executed' || !result.value.applied ||
      result.value.revision !== flag.revision) throw Error('execution');
  const current = await get_flags(request);
  if (!current.ok || current.page[0]?.fields.class !== true) throw Error('not committed');
  const replay = await post_flags(write, flag, options);
  if (!replay.ok || replay.outcome !== 'Replayed' || replay.route !== '/flags' ||
      !replay.committed) throw Error('replay');
  // @ts-expect-error a replay has no result payload
  if (replay.value !== undefined) throw Error('unexpected payload');
  const conflict = await post_flags(write, {...flag, enabled: false}, options);
  if (conflict.ok || conflict.kind !== 'problem' || conflict.problem.status !== 409 ||
      conflict.problem.code !== 'KEY_CONFLICT') throw Error('conflict');
  const stale = await post_flags(write, flag, {ifMatch: hidden.etag});
  if (stale.ok || stale.kind !== 'problem' || stale.problem.status !== 412) throw Error('stale');
  const refused = await post_flags(writer('unknown'), flag);
  if (refused.ok || refused.kind !== 'problem' || refused.problem.status !== 401) throw Error('auth');
  for (const body of ['{', '{"outcome":"Executed","result":{"applied":true,"revision":-1}}',
                      '{"outcome":"Replayed","committed":true,"route":"/other"}']) {
    const bad = await post_flags(async () => ({status: 200, body}), flag);
    if (bad.ok || bad.kind !== 'decode') throw Error('action decode');
  }
  // @ts-expect-error enabled must be boolean
  const badInput = await post_flags(write, {enabled: 1, revision: 0});
  if (badInput.ok || badInput.kind !== 'decode') throw Error('action input');
  await media();
  await subscriptions(owner);
}
void run();

async function media() {
  const send: MediaAdapter = async (method, path, bytes, supplied) => {
    const headers = {...supplied, Authorization: 'Bearer verified', Connection: 'close'};
    const body = bytes ?? null;
    const reply = await fetch('http://' + process.env.BANK + path, {method, headers, body});
    return {status: reply.status, body: new Uint8Array(await reply.arrayBuffer()), headers: reply.headers};
  };
  const missing = await media_file.download(send);
  if (missing.ok || missing.kind !== 'problem' || missing.problem.status !== 404 ||
      missing.problem.code !== 'NOT_FOUND') throw Error('missing');
  const answer = live_flags.decode(JSON.stringify({Answer: missing.problem}));
  if (answer.ok || answer.kind !== 'problem' || answer.problem.status !== 404) throw Error('answer');
  const bytes = Uint8Array.of(0, 255, 13, 10, 128);
  const saved = await media_file.upload(send, bytes);
  if (!saved.ok || saved.value !== 204) throw Error(JSON.stringify(saved));
  const file = await media_file.download(send);
  if (!file.ok || file.value.status !== 200 || file.value.bytes.join() !== bytes.join() ||
      file.value.contentType !== 'application/octet-stream') throw Error('download');
  const etag = file.value.etag;
  const part = await media_file.download(send, {range: 'bytes=1-2', ifRange: etag});
  if (!part.ok || part.value.status !== 206 || part.value.etag !== etag ||
      part.value.contentRange !== 'bytes 1-2/5' || part.value.bytes.join() !== '255,13') throw Error('range');
  const unchanged = await media_file.download(send, {ifNoneMatch: etag});
  if (!unchanged.ok || unchanged.value.status !== 304 || unchanged.value.etag !== etag) throw Error('etag');
  const outside = await media_file.download(send, {range: 'bytes=10-'});
  if (!outside.ok || outside.value.status !== 416 || outside.value.contentRange !== 'bytes */5') throw Error('416');
  const stale = await media_file.download(send, {ifMatch: '"wrong"'});
  if (stale.ok || stale.kind !== 'problem' || stale.problem.status !== 412) throw Error('if-match');
  const bad = await media_file.download(async () => ({status: 200, body: bytes, headers: new Headers()}));
  if (bad.ok || bad.kind !== 'decode') throw Error('missing metadata');
  for (const range of ['bytes=-2', 'bytes=2-30']) {
    const part = await media_file.download(send, {range});
    if (!part.ok || part.value.status !== 206) throw Error('clipped range');
  }
  const fallback = await media_file.download(send, {range: 'bytes=2-', ifRange: '"old"'});
  if (!fallback.ok || fallback.value.status !== 200) throw Error('if-range');
  const wrong: MediaAdapter = async () => ({status: 206, body: bytes.slice(2,4), headers: new Headers({
    'Accept-Ranges': 'bytes', 'Content-Length': '2', 'Content-Type': 'application/octet-stream',
    'Content-Range': 'bytes 2-3/5', ETag: etag})});
  if ((await media_file.download(wrong, {range:'bytes=1-2'})).ok ||
      (await media_file.download(wrong)).ok) throw Error('wrong range');
  for (const length of ['5','18446744073709551616']) {
    const reply: MediaAdapter = async () => ({status: 416, body: new Uint8Array(), headers: new Headers({
      'Accept-Ranges':'bytes', 'Content-Range':'bytes */' + length})});
    if ((await media_file.download(reply, {range:'bytes=1-2'})).ok ||
        (await media_file.download(reply, {range:'bytes=18446744073709551615-'})).ok !== (length === '5'))
      throw Error('invalid 416');
  }
  const ticket = await media_file.create(send);
  if (!ticket.ok) throw Error('create');
  const appended = await media_file.append(send, ticket.value, new Uint8Array(65536));
  if (!appended.ok || appended.value.offset !== '65536') throw Error('append');
  for (const offset of ['0','65536','65542']) {
    const ack: MediaAdapter = async () => ({status:204, body:new Uint8Array(),
      headers:new Headers({'Upload-Offset':offset})});
    if ((await media_file.append(ack, appended.value, bytes)).ok !== (offset === '65536')) throw Error('bad advance');
    if ((await media_file.finish(ack, appended.value, bytes)).ok) throw Error('accepted append as finish');
  }
  if (!(await media_file.append(send, appended.value, bytes)).ok) throw Error('partial chunk');
  const probe = await media_file.inspect(send, ticket.value.token);
  if (!probe.ok || probe.value.offset !== appended.value.offset) throw Error('offset');
  for (const offset of ['-1', '18446744073709551616']) {
    const invalid = {...ticket.value, offset};
    const never = async (): Promise<never> => { throw Error('sent invalid offset'); };
    if ((await media_file.append(never, invalid, bytes)).ok ||
        (await media_file.finish(never, invalid, bytes)).ok) throw Error('offset');
  }
  const conflict = await media_file.finish(send, ticket.value, new Uint8Array());
  if (conflict.ok || conflict.kind !== 'problem' || conflict.problem.code !== 'UPLOAD_OFFSET') throw Error('offset conflict');
  if (!(await media_file.finish(send, probe.value, bytes)).ok) throw Error('finish');
}

function listen(route: typeof live_flags | typeof live_by_owner, cursor?: string) {
  // Node 24 accepts headers in its WebSocketInit overload.
  const socket: WebSocket = Reflect.construct(WebSocket, ['ws://' + process.env.BANK + route.endpoint,
    {headers: {Authorization: 'Bearer verified'}}]);
  socket.onopen = () => socket.send(route.subscribe(cursor));
  return () => new Promise<unknown>((resolve, reject) => {
    const timeout = setTimeout(() => { socket.close(); reject(Error('live timeout')); }, 5000);
    socket.onerror = () => { clearTimeout(timeout); reject(Error('socket')); };
    socket.onmessage = event => { clearTimeout(timeout); resolve(event.data); };
  });
}

async function subscriptions(owner: string) {
  const flags = listen(live_flags);
  let purged = 0;
  const held = live_flags.hold(event => {
    if (event.ok && event.value === 'Revoked' && !held.page.length && held.cursor === undefined) purged++;
  });
  const buckets = live_by_owner.hold(event => {
    if (event.ok && event.value === 'Revoked' && !buckets.page.length && buckets.cursor === undefined) purged++;
  });
  const first = await flags();
  held.receive(first);
  const reset = live_flags.decode(first);
  if (!reset.ok || typeof reset.value === 'string' || !('Reset' in reset.value)) throw Error('no reset');
  const row = reset.value.Reset.page[0];
  if (!row || row.fields.class !== true || row.fields.type !== null) throw Error('reset');
  const resume = listen(live_flags, reset.value.Reset.cursor);
  const current = live_flags.decode(await resume());
  if (!current.ok || typeof current.value === 'string' || !('UpToDate' in current.value) ||
      current.value.UpToDate.cursor !== reset.value.Reset.cursor) throw Error('resume');
  const groups = listen(live_by_owner);
  const grouped = await groups();
  buckets.receive(grouped);
  const initial = live_by_owner.decode(grouped);
  if (!initial.ok || typeof initial.value === 'string' || !('Reset' in initial.value)) throw Error('group reset');
  const bucket = initial.value.Reset.page[0];
  if (!bucket || bucket.key !== owner || bucket.count !== 1n || bucket.sum !== 9223372036854775807n) throw Error('bucket');
  const next = flags(), totals = groups(), resumed = resume();
  const write = await post_change(writer('verified'), {enabled: false});
  if (!write.ok) throw Error('change');
  const update = live_flags.decode(await next);
  if (!update.ok || typeof update.value === 'string' || !('Delta' in update.value)) throw Error('no delta');
  const continued = live_flags.decode(await resumed);
  if (!continued.ok || JSON.stringify(continued.value) !== JSON.stringify(update.value)) throw Error('resume delta');
  const change = update.value.Delta.changes[0];
  if (!change || !('Update' in change) || change.Update.id !== row.id || change.Update.patch.class !== null ||
      'type' in change.Update.patch || update.value.Delta.cursor === reset.value.Reset.cursor) throw Error('patch');
  // @ts-expect-error balance is outside the flags projection
  if (change.Update.patch.balance !== undefined) throw Error('leak');
  const delta = live_by_owner.decode(await totals);
  if (!delta.ok || typeof delta.value === 'string' || !('Delta' in delta.value)) throw Error('group delta');
  const up = delta.value.Delta.changes[0];
  if (!up || !('Upsert' in up) || up.Upsert.bucket.key !== owner || up.Upsert.bucket.sum !== 9223372036854775806n ||
      up.Upsert.bucket.min !== up.Upsert.bucket.sum || up.Upsert.bucket.max !== up.Upsert.bucket.sum) throw Error('upsert');
  held.receive(await next);
  buckets.receive(await totals);
  if (held.cursor !== update.value.Delta.cursor || held.page[0]?.fields.class !== null ||
      buckets.page[0]?.sum !== up.Upsert.bucket.sum) throw Error('held delta');
  const revoked = flags(), removed = groups(), ended = resume();
  await get_owners(adapter('verified'));
  held.receive(await revoked);
  buckets.receive(await removed);
  await ended;
  if (purged !== 2) throw Error('retained data');
  const local = live_flags.hold(() => {});
  local.receive(JSON.stringify({Reset: {page: [{id:'a', fields:{type:true,class:true}}], cursor:'a'}}));
  local.receive(JSON.stringify({Delta: {changes:[{Update:{id:'a',patch:{class:null}}}],cursor:'b'}}));
  if (local.page[0]?.fields.type !== true || local.page[0]?.fields.class !== null) throw Error('merge');
  local.receive(JSON.stringify({Delta: {changes:[{Leave:{id:'a'}},
    {Enter:{at:0,row:{id:'a',fields:{type:false,class:true}}}}], cursor:'d'}}));
  const [moved] = local.page;
  if (local.page.length !== 1 || !moved || moved.fields.type !== false) throw Error('order');
  local.receive(JSON.stringify({Reset: {page: [], cursor:'c'}}));
  if (local.page.length || local.cursor !== 'c') throw Error('replace');
  for (const raw of ['"KeepAlive"', '"Revoked"', JSON.stringify({Delta: {cursor: 'c',
      changes: [{Leave: {id: row.id}}, {Enter: {at: 0, row}}]}})]) {
    if (!live_flags.decode(raw).ok) throw Error('live variant');
  }
  if (!live_by_owner.decode(JSON.stringify({Delta: {cursor: 'c', changes: [{Remove: {key: owner}}]}})).ok)
    throw Error('group removal');
  for (const raw of ['{', '"Quiet"', '{"Reset":{"cursor":"c","page":[{}]}}',
      '{"Delta":{"changes":[{"Update":{"id":"x","patch":{"balance":1}}}],"cursor":"c"}}',
      '{"Delta":{"changes":[{"Update":{"id":"x","patch":{"type":0}}}],"cursor":"c"}}']) {
    const result = live_flags.decode(raw);
    if (result.ok || result.kind !== 'decode') throw Error('live decode');
  }
  if (live_by_owner.decode('{"Reset":{"cursor":"c","page":[{"key":"x","count":-1,"sum":0,"min":null,"max":null}]}}').ok)
    throw Error('negative count');
}
