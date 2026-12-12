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

export type ClientResult<T> =
  | {ok: true; value: T; etag: string}
  | {ok: false; error: 'problem'; problem: Problem}
  | {ok: false; error: 'decode'};

export function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function problem(v: unknown, status: number): v is Problem {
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
    if (typeof etag === 'string' && Array.isArray(value) && value.every(row))
      return {ok: true, value, etag};
  } else if (problem(value, status)) {
    return {ok: false, error: 'problem', problem: value};
  }
  return {ok: false, error: 'decode'};
}
