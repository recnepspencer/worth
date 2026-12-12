import {parse, problem, record, wideInteger, type Failure} from './runtime';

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

export type GroupDelta<K> = {Upsert: {at: number; bucket: Bucket<K>}} | {Remove: {key: K}};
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

type EventResult<T, D> = {ok: true; value: LiveFrame<T, D>} | Failure;
type Apply<T, D> = (page: T[], change: D) => void;

export class Subscription<T, D> {
  private rows: T[] = [];
  private position: string | undefined;
  private closed = false;
  get page(): readonly T[] { return this.rows; }
  get cursor(): string | undefined { return this.position; }

  private readonly route: LiveRoute<T, D>;
  private readonly apply: Apply<T, D>;
  private readonly notify: (event: EventResult<T, D>) => void;

  constructor(route: LiveRoute<T, D>, apply: Apply<T, D>, notify: (event: EventResult<T, D>) => void) {
    this.route = route;
    this.apply = apply;
    this.notify = notify;
  }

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
          result = {ok: false, kind: 'decode'};
        }
      } else if (event.UpToDate.cursor !== this.position) {
        this.close();
        result = {ok: false, kind: 'decode'};
      }
    }
    this.notify(result);
  }
}

export class LiveRoute<T, D> {
  readonly endpoint = '/ws';
  readonly unsubscribe = '"Unsubscribe"';
  readonly keepAlive = '"KeepAlive"';

  readonly path: string;
  private readonly item: Guard<T>;
  private readonly delta: Guard<D>;
  private readonly apply: Apply<T, D>;
  private readonly wide: readonly string[];

  constructor(path: string, item: Guard<T>, delta: Guard<D>, apply: Apply<T, D>, wide: readonly string[]) {
    this.path = path;
    this.item = item;
    this.delta = delta;
    this.apply = apply;
    this.wide = wide;
  }

  hold(notify: (event: EventResult<T, D>) => void): Subscription<T, D> {
    return new Subscription(this, this.apply, notify);
  }

  subscribe(cursor?: string): string {
    const path = this.path, params = null;
    return JSON.stringify(cursor === undefined ? {Subscribe: {path, params}} : {Resume: {path, params, cursor}});
  }

  decode(raw: unknown): EventResult<T, D> {
    if (typeof raw !== 'string') return {ok: false, kind: 'decode'};
    let v: unknown;
    try { v = parse(raw, this.wide); }
    catch { return {ok: false, kind: 'decode'}; }
    if (frame(v, this.item, this.delta)) return {ok: true, value: v};
    if (size(v, 1) && record(v.Answer) && typeof v.Answer.status === 'number' &&
        Number.isInteger(v.Answer.status) && v.Answer.status >= 400 && v.Answer.status <= 599 &&
        problem(v.Answer, v.Answer.status)) return {ok: false, kind: 'problem', problem: v.Answer};
    return {ok: false, kind: 'decode'};
  }
}

export function pageRoute<R extends {id: string; fields: object}>(path: string, row: Guard<R>,
    patch: Guard<Partial<R['fields']>>, wide: readonly string[]): LiveRoute<R, RowDelta<R>> {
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
      if (!held) throw Error();
      page[index] = {...held, fields: {...held.fields, ...delta.Update.patch}};
    }
  }, wide);
}

export function groupRoute<K>(path: string, key: Guard<K>, wideKey: boolean): LiveRoute<Bucket<K>, GroupDelta<K>> {
  function bucket(v: unknown): v is Bucket<K> {
    return size(v, 5) && key(v.key) && wideInteger(v.count, true) && wideInteger(v.sum) &&
      (v.min === null || wideInteger(v.min)) && (v.max === null || wideInteger(v.max));
  }
  function change(v: unknown): v is GroupDelta<K> {
    if (!size(v, 1)) return false;
    const {Upsert, Remove} = v;
    return (size(Upsert, 2) && typeof Upsert.at === 'number' && Number.isSafeInteger(Upsert.at) &&
      Upsert.at >= 0 && bucket(Upsert.bucket)) || (size(Remove, 1) && key(Remove.key));
  }
  const wide = ['count', 'sum', 'min', 'max'];
  if (wideKey) wide.push('key');
  return new LiveRoute(path, bucket, change, (page, delta) => {
    if ('Remove' in delta) {
      const index = page.findIndex(b => b.key === delta.Remove.key);
      if (index < 0) throw Error();
      page.splice(index, 1);
    } else {
      const {at, bucket} = delta.Upsert;
      if (at > page.length) throw Error();
      page.splice(at, page[at]?.key === bucket.key ? 1 : 0, bucket);
    }
  }, wide);
}
