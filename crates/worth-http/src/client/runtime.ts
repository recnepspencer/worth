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
  | {ok: false; kind: 'problem'; problem: Problem}
  | {ok: false; kind: 'decode'};

export type ClientResult<T> = {ok: true; page: T; etag: string} | Failure;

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

export function integer(value: unknown, unsigned: boolean, bits = 32): value is number {
  return typeof value === 'number' && Number.isInteger(value) &&
    (unsigned ? value >= 0 && value < 2 ** bits : value >= -(2 ** (bits - 1)) && value < 2 ** (bits - 1));
}

export async function post<T>(request: ActionAdapter, path: string, input: object,
    output: (value: unknown) => value is T, options: ConditionalOptions, conditional: boolean): Promise<ActionResult<T>> {
  const headers: Record<string, string> = {'Content-Type': 'application/json'};
  if (options.idempotencyKey !== undefined) headers['Idempotency-Key'] = options.idempotencyKey;
  if (options.ifMatch !== undefined) {
    if (!conditional || !strongTag(options.ifMatch)) return {ok: false, kind: 'decode'};
    headers['If-Match'] = options.ifMatch;
  }
  const {status, body} = await request('POST', path, JSON.stringify(input), headers);
  let value: unknown;
  try { value = JSON.parse(body); }
  catch { return {ok: false, kind: 'decode'}; }
  if (status === 200 && record(value)) {
    if (value.outcome === 'Executed' && Object.keys(value).length === 2 && output(value.result))
      return {ok: true, outcome: 'Executed', value: value.result};
    if (value.outcome === 'Replayed' && Object.keys(value).length === 3 &&
        value.committed === true && value.route === path)
      return {ok: true, outcome: 'Replayed', committed: true, route: path};
  } else if (status !== 200 && problem(value, status)) {
    return {ok: false, kind: 'problem', problem: value};
  }
  return {ok: false, kind: 'decode'};
}

export function problem(v: unknown, status: number): v is Problem {
  return record(v) && v.status === status && typeof v.type === 'string' &&
    typeof v.title === 'string' && typeof v.code === 'string' &&
    typeof v.kind === 'string' && typeof v.retryable === 'boolean' &&
    typeof v.fix_hint === 'string' &&
    (v.gate_reason === undefined || typeof v.gate_reason === 'string');
}

export function wideInteger(n: unknown, unsigned = false): n is bigint {
  return typeof n === 'bigint' && (unsigned ? n >= 0n && n < (1n << 64n) :
    n >= -(1n << 63n) && n < (1n << 63n));
}

// Read the original integer token before a rounded JS number can escape.
// Only project wide fields within row data, never envelope fields like at.
export function parse(raw: string, wide: readonly string[]): unknown {
  if (!wide.length) return JSON.parse(raw);
  return JSON.parse(raw, (key: string, value: unknown, context?: {source?: string}) => {
    if (typeof value === 'number' && wide.includes(key)) {
      if (!context?.source || !/^-?[0-9]{1,20}$/.test(context.source)) throw Error();
      return BigInt(context.source);
    }
    if (record(value)) {
      if (key === 'Enter' && typeof value.at === 'bigint') value.at = Number(value.at);
      if (key === 'Answer' && typeof value.status === 'bigint') value.status = Number(value.status);
    }
    return value;
  });
}

export async function get<T>(request: RequestAdapter, path: string,
    row: (value: unknown) => value is T, wide: readonly string[]): Promise<ClientResult<T[]>> {
  const {status, body, etag} = await request('GET', path);
  let value: unknown;
  try { value = parse(body, status === 200 ? wide : []); }
  catch { return {ok: false, kind: 'decode'}; }
  if (status === 200) {
    if (strongTag(etag) && Array.isArray(value) && value.every(row))
      return {ok: true, page: value, etag};
  } else if (problem(value, status)) {
    return {ok: false, kind: 'problem', problem: value};
  }
  return {ok: false, kind: 'decode'};
}
