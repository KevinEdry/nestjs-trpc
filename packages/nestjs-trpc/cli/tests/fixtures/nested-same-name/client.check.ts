import type { AppRouter } from './server';

declare const client: ReturnType<AppRouter['createCaller']>;

export const staff: Promise<string> = client.admin.users.list();
export const members: Promise<number> = client.portal.users.list();
// @ts-expect-error admin.users.list returns a string
export const wrongStaff: Promise<number> = client.admin.users.list();
// @ts-expect-error portal.users.list returns a number
export const wrongMembers: Promise<string> = client.portal.users.list();
