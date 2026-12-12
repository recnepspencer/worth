export interface Problem {
  type: string;
  title: string;
  status: number;
  code: string;
  kind: string;
  retryable: boolean;
  fix_hint: string;
  gate_reason?: string;
}

export type RequestAdapter = (method: 'GET', path: string) =>
  Promise<{status: number; body: string; etag?: string | null}>;

export type Failure =
  | {ok: false; error: 'problem'; problem: Problem}
  | {ok: false; error: 'decode'};

export type ClientResult<T> = {ok: true; value: T; etag: string} | Failure;

export type ActionAdapter = (method: 'POST', path: string, body: string,
  headers: Record<string, string>) => Promise<{status: number; body: string}>;

export interface ActionOptions {
  idempotencyKey?: string;
}

export interface ConditionalOptions extends ActionOptions {
  ifMatch?: string;
}

export type ActionResult<T> =
  | {ok: true; outcome: 'Executed'; value: T}
  | {ok: true; outcome: 'Replayed'; committed: true; route: string}
  | Failure;

export function strongTag(tag: unknown): tag is string {
  return typeof tag === 'string' && /^"[!#-~]+"$/.test(tag);
}

export function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function integer(value: unknown, unsigned: boolean): value is number {
  return typeof value === 'number' && Number.isInteger(value) &&
    (unsigned ? value >= 0 && value <= 4294967295 : value >= -2147483648 && value <= 2147483647);
}

export async function post<T>(request: ActionAdapter, path: string, input: object,
    output: (value: unknown) => value is T, options: ConditionalOptions, conditional: boolean): Promise<ActionResult<T>> {
  const headers: Record<string, string> = {'Content-Type': 'application/json'};
  if (options.idempotencyKey !== undefined) headers['Idempotency-Key'] = options.idempotencyKey;
  if (options.ifMatch !== undefined) {
    if (!conditional || !strongTag(options.ifMatch)) return {ok: false, error: 'decode'};
    headers['If-Match'] = options.ifMatch;
  }
  const {status, body} = await request('POST', path, JSON.stringify(input), headers);
  let value: unknown;
  try { value = JSON.parse(body); }
  catch { return {ok: false, error: 'decode'}; }
  if (status === 200 && record(value)) {
    if (value.outcome === 'Executed' && Object.keys(value).length === 2 && output(value.result))
      return {ok: true, outcome: 'Executed', value: value.result};
    if (value.outcome === 'Replayed' && Object.keys(value).length === 3 &&
        value.committed === true && value.route === path)
      return {ok: true, outcome: 'Replayed', committed: true, route: path};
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
    (v.gate_reason === undefined || typeof v.gate_reason === 'string');
}

export async function get<T>(request: RequestAdapter, path: string,
    row: (value: unknown) => value is T): Promise<ClientResult<T[]>> {
  const {status, body, etag} = await request('GET', path);
  let value: unknown;
  try { value = JSON.parse(body); }
  catch { return {ok: false, error: 'decode'}; }
  if (status === 200) {
    if (strongTag(etag) && Array.isArray(value) && value.every(row))
      return {ok: true, value, etag};
  } else if (problem(value, status)) {
    return {ok: false, error: 'problem', problem: value};
  }
  return {ok: false, error: 'decode'};
}
