import {get_flags, get_owners, post_flags, type ActionAdapter, type RequestAdapter} from './client';

declare const process: {env: {BANK: string}};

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
  const page = await get_owners(request);
  if (!page.ok || page.value.length !== 1 || !/^".+"$/.test(page.etag)) throw Error('page');
  const row = page.value[0];
  const owner: string | null = row.fields.owner;
  if (typeof owner !== 'string' || Object.keys(row.fields).join() !== 'owner') throw Error('owner');
  // @ts-expect-error region participates only in ordering
  if (row.fields.region !== undefined) throw Error('region');
  const hidden = await get_flags(request);
  if (!hidden.ok || hidden.value[0].fields.type !== null ||
      hidden.value[0].fields.class !== null) throw Error('nulls');
  const shown = await get_flags(adapter('staff'));
  if (!shown.ok || shown.value[0].fields.type !== true) throw Error('visible');
  const denied = await get_owners(adapter('unknown'));
  if (denied.ok || denied.error !== 'problem' || denied.problem.status !== 401 ||
      denied.problem.code !== 'UNAUTHENTICATED' || denied.problem.retryable) throw Error('problem');
  for (const body of ['{', '[{"id":"id","fields":{"owner":1}}]', '[{"id":"id","fields":{}}]']) {
    const invalid = await get_owners(async () => ({status: 200, body, etag: page.etag}));
    if (invalid.ok || invalid.error !== 'decode') throw Error('decode');
  }
  const write = writer('verified');
  const flag = {enabled: true, revision: 4294967295};
  const options = {idempotencyKey: 'flag', ifMatch: hidden.etag};
  const result = await post_flags(write, flag, options);
  if (!result.ok || result.outcome !== 'Executed' || !result.value.applied ||
      result.value.revision !== flag.revision) throw Error('execution');
  const current = await get_flags(request);
  if (!current.ok || current.value[0].fields.class !== true) throw Error('not committed');
  const replay = await post_flags(write, flag, options);
  if (!replay.ok || replay.outcome !== 'Replayed' || replay.route !== '/flags' ||
      !replay.committed) throw Error('replay');
  // @ts-expect-error a replay has no result payload
  if (replay.value !== undefined) throw Error('unexpected payload');
  const conflict = await post_flags(write, {...flag, enabled: false}, options);
  if (conflict.ok || conflict.error !== 'problem' || conflict.problem.status !== 409 ||
      conflict.problem.code !== 'KEY_CONFLICT') throw Error('conflict');
  const stale = await post_flags(write, flag, {ifMatch: hidden.etag});
  if (stale.ok || stale.error !== 'problem' || stale.problem.status !== 412) throw Error('stale');
  const refused = await post_flags(writer('unknown'), flag);
  if (refused.ok || refused.error !== 'problem' || refused.problem.status !== 401) throw Error('auth');
  for (const body of ['{', '{"outcome":"Executed","result":{"applied":true,"revision":-1}}',
                      '{"outcome":"Replayed","committed":true,"route":"/other"}']) {
    const bad = await post_flags(async () => ({status: 200, body}), flag);
    if (bad.ok || bad.error !== 'decode') throw Error('action decode');
  }
  // @ts-expect-error enabled must be boolean
  const badInput = await post_flags(write, {enabled: 1, revision: 0});
  if (badInput.ok || badInput.error !== 'decode') throw Error('action input');
}
void run();
