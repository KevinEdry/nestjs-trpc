import { Router } from 'nestjs-trpc';
import { UsersProcedures } from './users/users.procedures';

@Router({ alias: 'portal', nested: { members: UsersProcedures } })
export class PortalRouter {}
