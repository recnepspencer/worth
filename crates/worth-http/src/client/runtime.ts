export interface Problem {
  type: string;
  title: string;
  status: number;
  code: string;
  kind: string;
  retryable: boolean;
  fix_hint: string;
  gate_reason?: string;
  gate_subject?: string;
}

export type RequestAdapter = (method: 'GET', path: string) =>
  Promise<{status: number; body: string; etag?: string | null}>;

export type Failure =
  | {ok: false; error: 'problem'; problem: Problem}
  | {ok: false; error: 'decode'};

export type ClientResult<T> = {ok: true; value: T; etag: string; next_cursor: string | null} | Failure;

export type ActionAdapter = (method: 'POST', path: string, body: string,
  headers: Record<string, string>) => Promise<{status: number; body: string}>;

export interface ActionOptions {
  idempotencyKey?: string;
  ifMatch?: string;
}

export type ActionResult<T> =
  | {ok: true; outcome: 'Executed'; value: T}
  | {ok: true; outcome: 'Replayed'; replayed: true; committed: true; route: string}
  | Failure;

export function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function integer(value: unknown, unsigned: boolean): value is number {
  return typeof value === 'number' && Number.isInteger(value) &&
    (unsigned ? value >= 0 && value <= 4294967295 : value >= -2147483648 && value <= 2147483647);
}

export async function post<T>(request: ActionAdapter, path: string, input: object,
    output: (value: unknown) => value is T, options: ActionOptions): Promise<ActionResult<T>> {
  const headers: Record<string, string> = {'Content-Type': 'application/json'};
  if (options.idempotencyKey !== undefined) headers['Idempotency-Key'] = options.idempotencyKey;
  if (options.ifMatch !== undefined) headers['If-Match'] = options.ifMatch;
  const {status, body} = await request('POST', path, JSON.stringify(input), headers);
  let value: unknown;
  try { value = JSON.parse(body); }
  catch { return {ok: false, error: 'decode'}; }
  if (status === 200 && record(value)) {
    if (value.outcome === 'Executed' && Object.keys(value).length === 2 && output(value.result))
      return {ok: true, outcome: 'Executed', value: value.result};
    if (value.outcome === 'Replayed' && Object.keys(value).length === 4 && value.replayed === true &&
        value.committed === true && value.route === path)
      return {ok: true, outcome: 'Replayed', replayed: true, committed: true, route: path};
  } else if (status !== 200 && problem(value, status)) {
    return {ok: false, error: 'problem', problem: value};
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

export async function get<T>(request: RequestAdapter, path: string,
    row: (value: unknown) => value is T, cursor?: string, limit?: number): Promise<ClientResult<T[]>> {
  const args: string[] = [];
  if (cursor !== undefined) args.push('cursor=' + encodeURIComponent(cursor));
  if (limit !== undefined) args.push('limit=' + limit);
  if (args.length) path += '?' + args.join('&');
  const {status, body, etag} = await request('GET', path);
  let value: unknown;
  try { value = JSON.parse(body); }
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
