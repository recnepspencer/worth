import {problem, record, type Failure} from './runtime';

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

type EventResult<T, D> = {ok: true; value: LiveFrame<T, D>} | Failure;
type Apply<T, D> = (page: T[], change: D) => void;

export class Subscription<T, D> {
  private rows: T[] = [];
  private position?: string;
  private closed = false;
  get page(): readonly T[] { return this.rows; }
  get cursor(): string | undefined { return this.position; }

  constructor(private route: LiveRoute<T, D>, private apply: Apply<T, D>,
              private notify: (event: EventResult<T, D>) => void) {}

  close(): void {
    this.rows = [];
    this.position = undefined;
    this.closed = true;
  }

  receive(raw: unknown): void {
    if (this.closed) return;
    let result = this.route.decode(raw);
    if (!result.ok || result.value === 'Revoked') this.close();
    else if (result.value !== 'KeepAlive') {
      const event = result.value;
      if ('Reset' in event) {
        this.rows = event.Reset.page;
        this.position = event.Reset.cursor;
      } else if ('Delta' in event) {
        try {
          if (this.position === undefined) throw Error();
          const rows = this.rows.slice();
          for (const change of event.Delta.changes) this.apply(rows, change);
          this.rows = rows;
          this.position = event.Delta.cursor;
        } catch {
          this.close();
          result = {ok: false, error: 'decode'};
        }
      } else if (event.UpToDate.cursor !== this.position) {
        this.close();
        result = {ok: false, error: 'decode'};
      }
    }
    this.notify(result);
  }
}

export class LiveRoute<T, D> {
  readonly endpoint = '/ws';
  readonly unsubscribe = '"Unsubscribe"';
  readonly keepAlive = '"KeepAlive"';

  constructor(readonly path: string, private item: Guard<T>, private delta: Guard<D>,
              private apply: Apply<T, D>, private grouped = false) {}

  hold(notify: (event: EventResult<T, D>) => void): Subscription<T, D> {
    return new Subscription(this, this.apply, notify);
  }

  subscribe(cursor?: string): string {
    const path = this.path, params = null;
    return JSON.stringify(cursor === undefined ? {Subscribe: {path, params}} : {Resume: {path, params, cursor}});
  }

  decode(raw: unknown): EventResult<T, D> {
    if (typeof raw !== 'string') return {ok: false, error: 'decode'};
    let v: unknown;
    try { v = JSON.parse(raw, this.grouped ? aggregate : undefined); }
    catch { return {ok: false, error: 'decode'}; }
    if (frame(v, this.item, this.delta)) return {ok: true, value: v};
    if (size(v, 1) && record(v.Answer) && typeof v.Answer.status === 'number' &&
        Number.isInteger(v.Answer.status) && v.Answer.status >= 400 && v.Answer.status <= 599 &&
        problem(v.Answer, v.Answer.status)) return {ok: false, error: 'problem', problem: v.Answer};
    return {ok: false, error: 'decode'};
  }
}

export function pageRoute<R extends {id: string; fields: object}>(path: string, row: Guard<R>,
    patch: Guard<Partial<R['fields']>>): LiveRoute<R, RowDelta<R>> {
  function change(v: unknown): v is RowDelta<R> {
    if (!size(v, 1)) return false;
    const {Enter, Leave, Update} = v;
    return (size(Enter, 2) && typeof Enter.at === 'number' && Number.isSafeInteger(Enter.at) &&
            Enter.at >= 0 && row(Enter.row)) ||
           (size(Leave, 1) && typeof Leave.id === 'string') ||
           (size(Update, 2) && typeof Update.id === 'string' && patch(Update.patch) &&
            Object.keys(Update.patch).length > 0);
  }
  return new LiveRoute(path, row, change, (page, delta) => {
    if ('Enter' in delta) {
      if (delta.Enter.at > page.length) throw Error();
      page.splice(delta.Enter.at, 0, delta.Enter.row);
      return;
    }
    const id = 'Leave' in delta ? delta.Leave.id : delta.Update.id;
    const index = page.findIndex(r => r.id === id);
    if (index < 0) throw Error();
    if ('Leave' in delta) page.splice(index, 1);
    else {
      const held = page[index];
      page[index] = {...held, fields: {...held.fields, ...delta.Update.patch}};
    }
  });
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
  return new LiveRoute(path, bucket, change, (page, delta) => {
    const id = 'Remove' in delta ? delta.Remove.key : delta.Upsert.key;
    const index = page.findIndex(b => b.key === id);
    if ('Remove' in delta) {
      if (index < 0) throw Error();
      page.splice(index, 1);
    } else if (index < 0) page.push(delta.Upsert);
    else page[index] = delta.Upsert;
  }, true);
}
