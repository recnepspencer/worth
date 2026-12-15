// createWorthAuth: a dependency-free browser client of a WorthSso's
// `/auth` routes. Bodies are WORTH binary: an 8-byte little-endian type
// tag, then each field in order; text and bytes carry a u32 length.
// The session lives in an HttpOnly cookie no script can read.

export interface WorthSession {
  principalKey: string;
  accessToken: string;
  expiresAtMicros: bigint;
}

export class WorthAuthError extends Error {
  constructor(readonly status: number) {
    super(`WORTH auth refused (${status})`);
  }
}

const utf8 = new TextEncoder();
const text = new TextDecoder("utf-8", { fatal: true });

function u32(n: number): Uint8Array {
  const out = new Uint8Array(4);
  new DataView(out.buffer).setUint32(0, n, true);
  return out;
}

function sized(bytes: Uint8Array): Uint8Array[] {
  return [u32(bytes.length), bytes];
}

function concat(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  parts.reduce((at, p) => (out.set(p, at), at + p.length), 0);
  return out;
}

function frame(tag: bigint, ...fields: Uint8Array[][]): Uint8Array {
  const head = new Uint8Array(8);
  new DataView(head.buffer).setBigUint64(0, tag, true);
  return concat([head, ...fields.flat()]);
}

class Reader {
  private at = 8;
  private readonly view: DataView;
  constructor(private readonly bytes: Uint8Array, tag: bigint) {
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (bytes.length < 8 || this.view.getBigUint64(0, true) !== tag) throw new WorthAuthError(0);
  }
  fixed(n: number): Uint8Array {
    if (this.at + n > this.bytes.length) throw new WorthAuthError(0);
    this.at += n;
    return this.bytes.slice(this.at - n, this.at);
  }
  sized(): Uint8Array {
    return this.fixed(new DataView(this.fixed(4).buffer).getUint32(0, true));
  }
  text(): string {
    return text.decode(this.sized());
  }
  i64(): bigint {
    return new DataView(this.fixed(8).buffer).getBigInt64(0, true);
  }
}

function unhex(hex: string): Uint8Array {
  return new Uint8Array((hex.match(/../g) ?? []).map((pair) => parseInt(pair, 16)));
}

const raw = (buffer: ArrayBuffer) => new Uint8Array(buffer);

export function createWorthAuth(base = "/auth") {
  async function call(path: string, body?: Uint8Array): Promise<Uint8Array> {
    const post = body !== undefined;
    const reply = await fetch(base + path, {
      method: post ? "POST" : "GET",
      credentials: "same-origin",
      headers: post ? { "Content-Type": "application/octet-stream" } : {},
      body: post ? body : undefined,
    });
    if (!reply.ok) throw new WorthAuthError(reply.status);
    return raw(await reply.arrayBuffer());
  }

  async function ceremony(path: string) {
    const r = new Reader(await call(path, new Uint8Array()), TAG_CEREMONY);
    return { challenge: r.fixed(32), rpId: r.text(), user: r.sized() };
  }

  function session(bytes: Uint8Array): WorthSession {
    const r = new Reader(bytes, TAG_SESSION);
    return { principalKey: text.decode(r.sized()), accessToken: r.text(), expiresAtMicros: r.i64() };
  }

  async function assert(challenge: Uint8Array, rpId: string): Promise<Uint8Array[][]> {
    const credential = (await navigator.credentials.get({
      publicKey: { challenge, rpId, userVerification: "required" },
    })) as PublicKeyCredential;
    const answer = credential.response as AuthenticatorAssertionResponse;
    return [raw(credential.rawId), raw(answer.authenticatorData), raw(answer.clientDataJSON), raw(answer.signature)].map(sized);
  }

  /// The step-up assertion a `WorthStepUp` challenge header asks for.
  async function stepUpProof(header: string): Promise<Uint8Array> {
    const asked = /intent="([0-9a-f]{64})", coverage="([0-9a-f]*)"/.exec(header);
    if (!asked) throw new WorthAuthError(401);
    const { challenge: nonce, rpId, user } = await ceremony("/stepup/begin");
    const bound = [utf8.encode("worth.sso.stepup.v1\0"), user, unhex(asked[1]), unhex(asked[2]), nonce];
    const signed = raw(await crypto.subtle.digest("SHA-256", concat(bound)));
    return frame(TAG_STEP_UP, [nonce], ...(await assert(signed, rpId)));
  }

  return {
    async signInWithPasskey(): Promise<WorthSession> {
      const { challenge, rpId } = await ceremony("/passkey/login/begin");
      const assertion = frame(TAG_ASSERTION, ...(await assert(challenge, rpId)));
      return session(await call("/passkey/login/finish", assertion));
    },

    async registerPasskey(): Promise<void> {
      const { challenge, rpId, user } = await ceremony("/passkey/register/begin");
      const name = text.decode(user);
      const credential = (await navigator.credentials.create({
        publicKey: {
          challenge,
          rp: { id: rpId, name: rpId },
          user: { id: raw(await crypto.subtle.digest("SHA-256", user)), name, displayName: name },
          pubKeyCredParams: [
            { type: "public-key", alg: -8 },
            { type: "public-key", alg: -7 },
          ],
          authenticatorSelection: { residentKey: "required", userVerification: "required" },
          attestation: "none",
        },
      })) as PublicKeyCredential;
      const made = credential.response as AuthenticatorAttestationResponse;
      await call("/passkey/register/finish", frame(TAG_NEW_PASSKEY, sized(raw(made.attestationObject)), sized(raw(made.clientDataJSON))));
    },

    /// POSTs to `url`; when it answers 401 with a WorthStepUp challenge,
    /// signs exactly that challenge with a passkey and POSTs the proof.
    async stepUp(url: string, init: RequestInit = {}): Promise<Response> {
      const first = await fetch(url, { ...init, method: "POST", body: new Uint8Array() });
      const header = first.headers.get("WWW-Authenticate");
      if (first.status !== 401 || !header?.startsWith("WorthStepUp ")) return first;
      return fetch(url, { ...init, method: "POST", body: await stepUpProof(header) });
    },

    async session(): Promise<WorthSession> {
      return session(await call("/session"));
    },

    async signOut(): Promise<void> {
      await call("/logout", new Uint8Array());
    },

    async enrollTotp(sha256 = false): Promise<{ secret: string; uri: string }> {
      const r = new Reader(await call("/totp/enroll", frame(TAG_TOTP_ENROLL, [new Uint8Array([sha256 ? 1 : 0])])), TAG_TOTP_SECRET);
      return { secret: r.text(), uri: r.text() };
    },

    async signInWithTotp(principalKey: string, code: string): Promise<WorthSession> {
      const body = frame(TAG_TOTP_SIGN_IN, sized(utf8.encode(principalKey)), sized(utf8.encode(code)));
      return session(await call("/totp/verify", body));
    },

    async redeemRecoveryCode(code: string): Promise<WorthSession> {
      return session(await call("/recovery/redeem", frame(TAG_RECOVERY, sized(utf8.encode(code)))));
    },

    /// The authorization a login page was sent `?tx=` for.
    async authTx(id: string) {
      const r = new Reader(await call(`/tx?id=${encodeURIComponent(id)}`), TAG_TX_VIEW);
      const asked = { client: r.text(), scope: r.text() };
      return {
        ...asked,
        /// Grants it to the signed-in user; navigate to the result.
        async complete(): Promise<string> {
          const done = await call("/tx/complete", frame(TAG_TX_COMPLETE, sized(utf8.encode(id))));
          return new Reader(done, TAG_REDIRECT).text();
        },
      };
    },
  };
}
