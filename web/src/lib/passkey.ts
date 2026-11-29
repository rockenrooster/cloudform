// WebAuthn glue: the server sends `{publicKey:{...}}` with binary fields as base64url and expects
// the standard `PublicKeyCredential.toJSON()` shape back. Uses the browser's JSON helpers when
// present, with a manual base64url fallback for older browsers.
import type { WebAuthnOptions } from '#lib/types.ts';

type Json = Record<string, any>;

const fromB64u = (s: string) =>
	Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/').padEnd(Math.ceil(s.length / 4) * 4, '=')), (c) =>
		c.charCodeAt(0)
	).buffer;

const toB64u = (b: ArrayBuffer | null | undefined) =>
	b ? btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '') : null;

const withIds = (list: Json[] | undefined) => list?.map((c) => ({ ...c, id: fromB64u(c.id) }));

const PKC = () => window.PublicKeyCredential as unknown as Json | undefined;

export const passkeysSupported = () => typeof window !== 'undefined' && !!window.PublicKeyCredential;

function toJSON(cred: PublicKeyCredential): Json {
	if (typeof (cred as Json).toJSON === 'function') return (cred as Json).toJSON();
	const r = cred.response as Json;
	const response: Json = { clientDataJSON: toB64u(r.clientDataJSON) };
	if (r.attestationObject) {
		response.attestationObject = toB64u(r.attestationObject);
		response.transports = r.getTransports?.() ?? [];
	} else {
		response.authenticatorData = toB64u(r.authenticatorData);
		response.signature = toB64u(r.signature);
		response.userHandle = toB64u(r.userHandle);
	}
	return {
		id: cred.id,
		rawId: toB64u(cred.rawId),
		type: cred.type,
		response,
		clientExtensionResults: cred.getClientExtensionResults(),
		authenticatorAttachment: cred.authenticatorAttachment ?? null
	};
}

/** Registers a new passkey; returns the credential JSON for `/account/passkeys/finish`. */
export async function createPasskey(opts: WebAuthnOptions) {
	const pk = opts.publicKey as Json;
	const publicKey = PKC()?.parseCreationOptionsFromJSON
		? PKC()!.parseCreationOptionsFromJSON(pk)
		: { ...pk, challenge: fromB64u(pk.challenge), user: { ...pk.user, id: fromB64u(pk.user.id) }, excludeCredentials: withIds(pk.excludeCredentials) };
	const cred = (await navigator.credentials.create({ publicKey })) as PublicKeyCredential | null;
	if (!cred) throw new Error('No passkey was created.');
	return toJSON(cred);
}

/** Signs in with a passkey; returns the assertion JSON for `/auth/mfa`. */
export async function getPasskey(opts: WebAuthnOptions) {
	const pk = opts.publicKey as Json;
	const publicKey = PKC()?.parseRequestOptionsFromJSON
		? PKC()!.parseRequestOptionsFromJSON(pk)
		: { ...pk, challenge: fromB64u(pk.challenge), allowCredentials: withIds(pk.allowCredentials) };
	const cred = (await navigator.credentials.get({ publicKey })) as PublicKeyCredential | null;
	if (!cred) throw new Error('No passkey was used.');
	return toJSON(cred);
}

/** Plain-words message for a failed WebAuthn ceremony. */
export function passkeyError(e: unknown) {
	const name = (e as Error)?.name;
	if (name === 'NotAllowedError') return 'The passkey request was cancelled or timed out. Try again.';
	if (name === 'InvalidStateError') return 'This device already has a passkey for your account.';
	if (name === 'SecurityError') return 'Passkeys need a secure (HTTPS) address that matches this server.';
	return (e as Error)?.message || 'The passkey did not work. Try again.';
}
