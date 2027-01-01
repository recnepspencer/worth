import {bind, parseWire, readPath, wire, problem, record, type Failure} from './runtime';

export type LiveFrame<T, D> =
  | {Reset: {page: T[]; cursor: string}}
  | {Delta: {changes: D[]; cursor: string}}
  | {UpToDate: {cursor: string}}
  | 'KeepAlive' | 'Revoked';

export type RowDelta<R extends {fields: object}> =
  | {Enter: {at: number; row: R}}
  | {Leave: {id: string}}
  | {Update: {id: string; patch: Partial<R['fields']>}};

export interface Bucket<K> {
  key: K;
  count: bigint;
  sum: bigint;
  min: bigint | null;
  max: bigint | null;
}

export type GroupDelta<K> = {Upsert: Bucket<K>} | {Remove: {key: K}};
type Guard<T> = (value: unknown) => value is T;

function size(v: unknown, n: number): v is Record<string, unknown> {
  return record(v) && Object.keys(v).length === n;
}

function frame<T, D>(v: unknown, item: Guard<T>, delta: Guard<D>): v is LiveFrame<T, D> {
  if (v === 'KeepAlive' || v === 'Revoked') return true;
  if (!size(v, 1)) return false;
  const {Reset, Delta, UpToDate} = v;
  return (size(Reset, 2) && typeof Reset.cursor === 'string' &&
          Array.isArray(Reset.page) && Reset.page.every(item)) ||
         (size(Delta, 2) && typeof Delta.cursor === 'string' &&
          Array.isArray(Delta.changes) && Delta.changes.every(delta)) ||
         (size(UpToDate, 1) && typeof UpToDate.cursor === 'string');
}

// JSON.parse may have rounded a total before the reviver runs. Use the
// original token, and fail closed on engines without source access.
function aggregate(key: string, value: unknown, context?: {source?: string}): unknown {
  if (typeof value !== 'number' || !['count', 'sum', 'min', 'max'].includes(key)) return value;
  if (!context?.source || !/^-?[0-9]{1,20}$/.test(context.source)) throw Error();
  return BigInt(context.source);
}

export class LiveRoute<T, D> {
  readonly endpoint = '/ws';
  readonly unsubscribe = '"Unsubscribe"';
  readonly keepAlive = '"KeepAlive"';

  constructor(readonly path: string, private item: Guard<T>, private delta: Guard<D>,
              private grouped = false, private params: object | null = null, private wide: string[] = []) {}

  // Open this URL with Accept: text/event-stream. Pass each event.data to decode.
  get ssePath(): string { return readPath(this.path, this.params ?? {}); }

  subscribe(cursor?: string): string {
    const path = this.path, params = this.params;
    return wire(cursor === undefined ? {Subscribe: {path, params}} : {Resume: {path, params, cursor}});
  }

  decode(raw: unknown): {ok: true; value: LiveFrame<T, D>} | Failure {
    if (typeof raw !== 'string') return {ok: false, error: 'decode'};
    let v: unknown;
    try { v = this.grouped ? JSON.parse(raw, aggregate) : parseWire(raw, this.wide); }
    catch { return {ok: false, error: 'decode'}; }
    if (frame(v, this.item, this.delta)) return {ok: true, value: v};
    if (size(v, 1) && record(v.Answer) && typeof v.Answer.status === 'number' &&
        Number.isInteger(v.Answer.status) && v.Answer.status >= 400 && v.Answer.status <= 599 &&
        problem(v.Answer, v.Answer.status)) return {ok: false, error: 'problem', problem: v.Answer};
    return {ok: false, error: 'decode'};
  }
}

export function pageRoute<R extends {fields: object}>(path: string, row: Guard<R>,
    patch: Guard<Partial<R['fields']>>, params: object, wide: string[]): LiveRoute<R, RowDelta<R>> {
  function change(v: unknown): v is RowDelta<R> {
    if (!size(v, 1)) return false;
    const {Enter, Leave, Update} = v;
    return (size(Enter, 2) && typeof Enter.at === 'number' && Number.isSafeInteger(Enter.at) &&
            Enter.at >= 0 && row(Enter.row)) ||
           (size(Leave, 1) && typeof Leave.id === 'string') ||
           (size(Update, 2) && typeof Update.id === 'string' && patch(Update.patch) &&
            Object.keys(Update.patch).length > 0);
  }
  const bound = bind(path, params);
  return new LiveRoute(bound.path, row, change, false, Object.keys(bound.body).length ? bound.body : null, wide);
}

function signed(n: unknown): n is bigint {
  return typeof n === 'bigint' && n >= -(1n << 63n) && n < (1n << 63n);
}

export function groupRoute<K>(path: string, key: Guard<K>): LiveRoute<Bucket<K>, GroupDelta<K>> {
  function bucket(v: unknown): v is Bucket<K> {
    return size(v, 5) && key(v.key) && typeof v.count === 'bigint' && v.count >= 0n &&
      v.count < (1n << 64n) && signed(v.sum) && (v.min === null || signed(v.min)) &&
      (v.max === null || signed(v.max));
  }
  function change(v: unknown): v is GroupDelta<K> {
    return size(v, 1) && (bucket(v.Upsert) || (size(v.Remove, 1) && key(v.Remove.key)));
  }
  return new LiveRoute(path, bucket, change, true);
}
