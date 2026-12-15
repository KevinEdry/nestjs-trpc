import { SetMetadata } from '@nestjs/common';
import type { Type } from '@nestjs/common';
import { ROUTER_METADATA_KEY } from '../trpc.constants';

/**
 * Decorator that marks a class as a TRPC router that can receive inbound
 * requests and produce responses.
 *
 * An TRPC Router responds to inbound HTTP Requests and produces HTTP Responses.
 * It defines a class that provides the context for one or more related procedures that correspond to HTTP request methods and associated routes
 * for example `Query /trpc/userRouter.getUsers`, `Mutation /trpc/userRouter.createUser`.
 *
 *
 * @param {object} args configuration object specifying:
 * - `alias` - string that defines a router alias. The alias is used both in the auto schema file generation, and for the actual api access.
 * - `nested` - map of public names to procedure providers or groups of them, served under this router, for example `admin.users.list`. Mounted procedures run this router's middlewares first.
 *
 * @see [Routers](https://nestjs-trpc.io/docs/routers)
 *
 * @publicApi
 */
export function Router(args?: RouterOptions): ClassDecorator {
  const metadata = args?.nested
    ? { alias: args.alias, nested: args.nested }
    : { alias: args?.alias };
  return SetMetadata(ROUTER_METADATA_KEY, metadata);
}

/**
 * A level of a nested route group. A class mounts the `@Query()`, `@Mutation()`
 * and `@Subscription()` methods of that provider. A plain object groups child
 * paths. `{ procedures, nested }` gives a level both its own procedures and children.
 */
export interface NestedRouterMap {
  [key: string]: NestedRouterEntry;
}

export type NestedRouterEntry =
  | Type<unknown>
  | NestedRouterMap
  | { procedures: Type<unknown>; nested?: NestedRouterMap };

export interface RouterOptions {
  alias?: string;
  nested?: NestedRouterMap;
}
