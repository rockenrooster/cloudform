import type { Alert, Me, ServerInfo } from '#lib/types.ts';

declare global {
	namespace App {
		interface Error {
			message: string;
			/** Stable ApiError code (`offline`, `not_found`, `home_only`, ...). */
			code?: string;
		}
		interface PageData {
			info?: ServerInfo;
			me?: Me;
			alerts?: Alert[];
		}
		interface PageState {
			/** Set while the photo viewer is open, so Back closes it. */
			viewer?: boolean;
		}
	}
}

export {};
