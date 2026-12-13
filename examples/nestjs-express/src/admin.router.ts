import { Router, UseMiddlewares } from 'nestjs-trpc';
import { AccountsProcedures } from './admin/accounts.procedures';
import { ProtectedMiddleware } from './protected.middleware';

@Router({
  alias: 'admin',
  nested: {
    accounts: {
      procedures: AccountsProcedures,
      nested: { archived: AccountsProcedures },
    },
    support: { accounts: AccountsProcedures },
  },
})
@UseMiddlewares(ProtectedMiddleware)
export class AdminRouter {}
