export interface Problem {
  type: string;
  title: string;
  status: number;
  code: string;
  kind: string;
  retryable: boolean;
  fix_hint: string;
  say?: string;
  refusal?: string;
  gate_reason?: string;
  gate_subject?: string;
}

export type RequestAdapter = (method: 'GET', path: string) =>
  Promise<{status: number; body: string; etag?: string | null}>;

export type Failure =
  | {ok: false; error: 'problem'; problem: Problem; challenge?: string}
  | {ok: false; error: 'decode'};

export type ClientResult<T> = {ok: true; value: T; etag: string; next_cursor: string | null} | Failure;

export type ActionAdapter = (method: 'POST', path: string, body: string,
  headers: Record<string, string>) => Promise<{status: number; body: string; challenge?: string}>;

export interface ActionOptions {
  idempotencyKey?: string;
  ifMatch?: string;
  proof?: string;
}

export type ActionResult<T> =
  | {ok: true; outcome: 'Executed'; value: T}
  | {ok: true; outcome: 'Replayed'; replayed: true; committed: true; route: string}
  | Failure;

export function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function wideInteger(value: unknown, unsigned: boolean): value is bigint {
  return typeof value === 'bigint' && (unsigned
    ? value >= 0n && value < (1n << 64n)
    : value >= -(1n << 63n) && value < (1n << 63n));
}

export function integer(value: unknown, unsigned: boolean): value is number {
  return typeof value === 'number' && Number.isInteger(value) &&
    (unsigned ? value >= 0 && value <= 4294967295 : value >= -2147483648 && value <= 2147483647);
}

// Keep integer tokens exact. Engines without source access or rawJSON must
// fail closed instead of rounding amounts in a review or a signed request.
export function parseWire(text: string, wide: readonly string[], scalar = false): unknown {
  if (!wide.length && !scalar) return JSON.parse(text);
  const tokens = new WeakMap<object, Map<string, string>>();
  return JSON.parse(text, function(this: object, key: string, value: unknown, context?: {source?: string}) {
    if (typeof value === 'number' && (wide.includes(key) || (scalar && key === 'result'))) {
      if (!context?.source || !/^-?[0-9]{1,20}$/.test(context.source)) throw Error();
      if (scalar && key === 'result') return BigInt(context.source);
      const entries = tokens.get(this) ?? new Map<string, string>();
      entries.set(key, context.source);
      tokens.set(this, entries);
    }
    if (record(value) && ['fields', 'patch', 'result', 'review'].includes(key)) {
      for (const [field, token] of tokens.get(value) ?? []) value[field] = BigInt(token);
    }
    return value;
  });
}

export function wire(value: unknown): string {
  return JSON.stringify(value, (_, item) => typeof item === 'bigint'
    ? (JSON as unknown as {rawJSON: (token: string) => unknown}).rawJSON(item.toString()) : item);
}

export function bind(template: string, input: object) {
  const body: Record<string, unknown> = {...input};
  const path = template.replace(/\{([^}]+)\}/g, (_, name: string) => {
    const part = String(body[name]);
    delete body[name];
    if (!part || part === '.' || part === '..') throw Error('invalid path parameter');
    return encodeURIComponent(part);
  });
  return {path, body};
}

export type Review<T> = {ok: true; digest: string; review: T} | Failure;
export type Vote = {ok: true; digest: string; outcome: 'Recorded' | 'Counted' | 'AlreadyCounted'} | Failure;

export async function plan<T extends object>(request: ActionAdapter, template: string, input: T,
    check: (value: unknown) => value is T, wide: string[]): Promise<Review<T>> {
  if (!check(input)) return {ok: false, error: 'decode'};
  const {path, body} = bind(template, input);
  const reply = await request('POST', path + '/plan', wire(body), {'Content-Type': 'application/json'});
  try {
    const value = parseWire(reply.body, reply.status === 200 ? wide : []);
    if (reply.status === 200 && record(value) && typeof value.digest === 'string' && check(value.review))
      return {ok: true, digest: value.digest, review: value.review};
    if (problem(value, reply.status)) return {ok: false, error: 'problem', problem: value};
  } catch {}
  return {ok: false, error: 'decode'};
}

export async function approve(request: ActionAdapter, template: string, input: object, digest: string): Promise<Vote> {
  const {path, body: payload} = bind(template, input);
  const reply = await request('POST', path + '/approve', wire({payload, digest}), {'Content-Type': 'application/json'});
  try {
    const value: unknown = JSON.parse(reply.body);
    if (reply.status === 200 && record(value) && value.digest === digest &&
        (value.outcome === 'Counted' || value.outcome === 'Recorded' || value.outcome === 'AlreadyCounted'))
      return {ok: true, digest, outcome: value.outcome};
    if (problem(value, reply.status)) return {ok: false, error: 'problem', problem: value};
  } catch {}
  return {ok: false, error: 'decode'};
}

export async function post<T>(request: ActionAdapter, path: string, input: object,
    output: (value: unknown) => value is T, options: ActionOptions, wide: string[], scalar: boolean, digest?: string): Promise<ActionResult<T>> {
  const headers: Record<string, string> = {'Content-Type': 'application/json'};
  if (options.idempotencyKey !== undefined) headers['Idempotency-Key'] = options.idempotencyKey;
  if (options.ifMatch !== undefined) headers['If-Match'] = options.ifMatch;
  if (options.proof !== undefined) headers['Worth-Proof'] = options.proof;
  const bound = bind(path, input);
  path = bound.path + (digest === undefined ? '' : '/execute');
  const payload = bound.body;
  const {status, body, challenge} = await request('POST', path, wire(digest === undefined ? payload : {payload, digest}), headers);
  let value: unknown;
  try { value = status === 200 ? parseWire(body, wide, scalar) : JSON.parse(body); }
  catch { return {ok: false, error: 'decode'}; }
  if (status === 200 && record(value)) {
    if (value.outcome === 'Executed' && Object.keys(value).length === 2 && output(value.result))
      return {ok: true, outcome: 'Executed', value: value.result};
    if (value.outcome === 'Replayed' && Object.keys(value).length === 4 && value.replayed === true &&
        value.committed === true && value.route === path)
      return {ok: true, outcome: 'Replayed', replayed: true, committed: true, route: path};
  } else if (status !== 200 && problem(value, status)) {
    return {ok: false, error: 'problem', problem: value, challenge};
  }
  return {ok: false, error: 'decode'};
}

export function problem(v: unknown, status: number): v is Problem {
  return record(v) && v.status === status && typeof v.type === 'string' &&
    typeof v.title === 'string' && typeof v.code === 'string' &&
    typeof v.kind === 'string' && typeof v.retryable === 'boolean' &&
    typeof v.fix_hint === 'string' &&
    (v.gate_reason === undefined || typeof v.gate_reason === 'string') &&
    (v.gate_subject === undefined || typeof v.gate_subject === 'string');
}

export function readPath(path: string, params: object, cursor?: string, limit?: number): string {
  const args: string[] = [];
  const bound = bind(path, params);
  path = bound.path;
  if (Object.keys(bound.body).length) {
    const bytes = new TextEncoder().encode(wire(bound.body));
    const text = Array.from(bytes, b => String.fromCharCode(b)).join('');
    args.push('params=' + btoa(text).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, ''));
  }
  if (cursor !== undefined) args.push('cursor=' + encodeURIComponent(cursor));
  if (limit !== undefined) args.push('limit=' + limit);
  if (args.length) path += '?' + args.join('&');
  return path;
}

export async function get<T>(request: RequestAdapter, path: string,
    row: (value: unknown) => value is T, cursor?: string, limit?: number, params: object = {}, wide: string[] = []): Promise<ClientResult<T[]>> {
  path = readPath(path, params, cursor, limit);
  const {status, body, etag} = await request('GET', path);
  let value: unknown;
  try { value = parseWire(body, status === 200 ? wide : []); }
  catch { return {ok: false, error: 'decode'}; }
  if (status === 200) {
    if (typeof etag === 'string' && record(value) && Object.keys(value).length === 2 &&
        Array.isArray(value.rows) && value.rows.every(row) &&
        (value.next_cursor === null || typeof value.next_cursor === 'string'))
      return {ok: true, value: value.rows, etag, next_cursor: value.next_cursor};
  } else if (problem(value, status)) {
    return {ok: false, error: 'problem', problem: value};
  }
  return {ok: false, error: 'decode'};
}
