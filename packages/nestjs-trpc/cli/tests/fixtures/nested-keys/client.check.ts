import type { AppRouter } from './server';

declare const client: ReturnType<AppRouter['createCaller']>;

export const paidUsers: Promise<Array<string>> = client.admin['paid-users'].list();
export const quoted: Promise<Array<string>> = client.admin["it's"]['a"b'].list();
// @ts-expect-error the mounted list returns strings
export const wrong: Promise<Array<number>> = client.admin['paid-users'].list();
