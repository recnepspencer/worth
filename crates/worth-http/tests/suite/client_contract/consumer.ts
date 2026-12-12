import {get_flags, get_owners, type RequestAdapter} from './client';

declare const process: {env: {BANK: string}};

function adapter(identity: string): RequestAdapter {
  return async (method, path) => {
    const headers = {Authorization: 'Bearer ' + identity, Connection: 'close'};
    const response = await fetch('http://' + process.env.BANK + path, {method, headers});
    return {status: response.status, body: await response.text(), etag: response.headers.get('etag')};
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
}
void run();
