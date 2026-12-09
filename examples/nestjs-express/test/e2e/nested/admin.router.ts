import { Router } from 'nestjs-trpc';
import { PaidUsers, UsersProcedures as Users } from './index';

@Router({
  alias: 'admin',
  nested: {
    users: { procedures: Users, nested: { paid: PaidUsers } },
  },
})
export class AdminRouter {}
