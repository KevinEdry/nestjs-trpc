import { Router } from 'nestjs-trpc';
import { UsersProcedures } from './members/users.procedures';

@Router({ alias: 'portal', nested: { users: UsersProcedures } })
export class PortalRouter {}
