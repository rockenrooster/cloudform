import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = async () => ({ devices: await api.devices() });
