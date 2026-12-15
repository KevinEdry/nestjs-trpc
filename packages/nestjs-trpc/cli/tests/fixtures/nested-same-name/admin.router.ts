import { Router } from 'nestjs-trpc';
import { UsersProcedures } from './staff/users.procedures';

@Router({ alias: 'admin', nested: { users: UsersProcedures } })
export class AdminRouter {}
