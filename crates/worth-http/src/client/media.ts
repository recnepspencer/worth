import {problem, type Failure} from './runtime';

export interface MediaResponse {
  status: number;
  body: Uint8Array;
  headers: {get(name: string): string | null};
}

export type MediaAdapter = (method: 'GET' | 'POST', path: string, body: Uint8Array<ArrayBuffer> | undefined,
  headers: Record<string, string>) => Promise<MediaResponse>;

export interface DownloadOptions {
  ifMatch?: string;
  ifNoneMatch?: string;
  range?: string;
  ifRange?: string;
}

export type Download =
  | {status: 200; bytes: Uint8Array; etag: string; contentType: string}
  | {status: 206; bytes: Uint8Array; etag: string; contentType: string; contentRange: string}
  | {status: 304; etag: string}
  | {status: 416; contentRange: string};

export interface Upload {
  token: string;
  offset: string;
}

type Result<T> = {ok: true; value: T} | Failure;
const invalid: Failure = Object.freeze({ok: false, kind: 'decode'});
const binary = 'application/octet-stream';

function refusal({status, body, headers}: MediaResponse): Failure {
  if (status < 400 || status > 599 || !Number.isInteger(status) ||
      headers.get('Content-Type') !== 'application/problem+json') return invalid;
  try {
    const v: unknown = JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(body));
    if (problem(v, status)) return {ok: false, kind: 'problem', problem: v};
  } catch { return invalid; }
  return invalid;
}

function offset(reply: MediaResponse, token: string | null, status: number): Result<Upload> {
  const next = reply.headers.get('Upload-Offset');
  if (reply.status !== status) return refusal(reply);
  if (!(reply.body instanceof Uint8Array) || reply.body.length || !token || !/^[A-Za-z0-9_-]+$/.test(token) ||
      next === null || !validOffset(next)) return invalid;
  return {ok: true, value: {token, offset: next}};
}

function validOffset(offset: string): boolean {
  return typeof offset === 'string' && /^[0-9]{1,20}$/.test(offset) && BigInt(offset) < limit;
}

function chunk(op: string, upload: Upload) {
  return {'Upload-Operation': op, 'Upload-Token': upload.token,
          'Upload-Offset': upload.offset, 'Content-Type': binary};
}

const limit = 1n << 64n;

function interval(range: string, length: bigint): string | undefined {
  const match = /^bytes=\s*(\d*)-(\d*)\s*$/i.exec(range);
  if (!match || !length) return;
  const [, left = '', right = ''] = match;
  if (!left && !right) return;
  const last = length - 1n;
  const start = left ? BigInt(left) : length - BigInt(right);
  const end = left && right ? BigInt(right) : last;
  if (start > end || start > last) return;
  return 'bytes ' + (start < 0n ? 0n : start) + '-' + (end > last ? last : end) + '/' + length;
}

function matches(tags: string | undefined, etag: string, weak = false): boolean {
  return tags === '*' || !!tags?.split(',').some(t =>
    (weak ? t.trim().replace(/^W\//, '') : t.trim()) === etag);
}

export class MediaRoute {
  readonly path: string;
  readonly field: string;
  constructor(path: string, field: string) {
    this.path = path;
    this.field = field;
  }

  async create(send: MediaAdapter): Promise<Result<Upload>> {
    const reply = await send('POST', this.path, new Uint8Array(), {'Upload-Operation': 'create'});
    const result = offset(reply, reply.headers.get('Upload-Token'), 201);
    return result.ok && result.value.offset !== '0' ? invalid : result;
  }

  async inspect(send: MediaAdapter, token: string): Promise<Result<Upload>> {
    return offset(await send('GET', this.path, undefined, {'Upload-Token': token}), token, 204);
  }

  async append(send: MediaAdapter, upload: Upload, bytes: Uint8Array<ArrayBuffer>): Promise<Result<Upload>> {
    if (!validOffset(upload.offset)) return invalid;
    const start = BigInt(upload.offset);
    const end = start + BigInt(bytes.length);
    const result = offset(await send('POST', this.path, bytes, chunk('append', upload)), upload.token, 204);
    if (result.ok && (BigInt(result.value.offset) < start || BigInt(result.value.offset) > end)) return invalid;
    return result;
  }

  async finish(send: MediaAdapter, upload: Upload, bytes: Uint8Array<ArrayBuffer>): Promise<Result<204>> {
    if (!validOffset(upload.offset)) return invalid;
    const reply = await send('POST', this.path, bytes, chunk('finish', upload));
    if (reply.status === 204 && reply.body instanceof Uint8Array && reply.body.length === 0 &&
        reply.headers.get("Upload-Offset") === null) return {ok: true, value: 204};
    return refusal(reply);
  }

  async upload(send: MediaAdapter, bytes: Uint8Array<ArrayBuffer>): Promise<Result<204>> {
    if (!(bytes instanceof Uint8Array)) return invalid;
    const start = await this.create(send);
    return start.ok ? this.finish(send, start.value, bytes) : start;
  }

  async download(send: MediaAdapter, options: DownloadOptions = {}): Promise<Result<Download>> {
    const request: Record<string, string> = {};
    if (options.ifMatch !== undefined) request['If-Match'] = options.ifMatch;
    if (options.ifNoneMatch !== undefined) request['If-None-Match'] = options.ifNoneMatch;
    if (options.range !== undefined) request.Range = options.range;
    if (options.ifRange !== undefined) request['If-Range'] = options.ifRange;
    const {range, ifRange, ifMatch, ifNoneMatch} = options;
    const reply = await send('GET', this.path, undefined, request);
    const {status, headers, body: bytes} = reply;
    if (!(bytes instanceof Uint8Array)) return invalid;
    if (status !== 200 && status !== 206 && status !== 304 && status !== 416) return refusal(reply);
    if (headers.get('Accept-Ranges') !== 'bytes') return invalid;
    const contentRange = headers.get('Content-Range');
    if (status === 416) {
      const length = /^bytes [*]\/(\d{1,20})$/.exec(contentRange ?? '')?.[1];
      return !bytes.length && range !== undefined && contentRange && length &&
        BigInt(length) < limit && !interval(range, BigInt(length)) && ifNoneMatch !== '*'
        ? {ok: true, value: {status, contentRange}} : invalid;
    }
    const etag = headers.get('ETag');
    if (!etag || !/^"[A-Za-z0-9_-]{43}"$/.test(etag) ||
        (ifMatch !== undefined && !matches(ifMatch, etag))) return invalid;
    if (matches(ifNoneMatch, etag, true) !== (status === 304)) return invalid;
    if (status === 304) return bytes.length || contentRange !== null ? invalid : {ok: true, value: {status, etag}};
    const contentType = headers.get('Content-Type');
    if (contentType !== binary || headers.get('Content-Length') !== String(bytes.length)) return invalid;
    const partial = range !== undefined && (ifRange === undefined || ifRange === etag);
    if (status === 200) return partial || contentRange !== null ? invalid : {ok: true, value: {status, bytes, etag, contentType}};
    if (!partial || !contentRange) return invalid;
    const span = /^bytes (\d{1,20})-(\d{1,20})\/(\d{1,20})$/.exec(contentRange);
    if (!span?.[1] || !span[2] || !span[3] || !bytes.length || BigInt(span[3]) >= limit || interval(range, BigInt(span[3])) !== contentRange ||
        BigInt(span[2]) - BigInt(span[1]) + 1n !== BigInt(bytes.length)) return invalid;
    return {ok: true, value: {status, bytes, etag, contentType, contentRange}};
  }
}
