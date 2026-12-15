import { Query, Router, UseMiddlewares } from 'nestjs-trpc';
import { z } from 'zod';
import { UsersProcedures } from '@/users';
import { PaidUsersProcedures } from './users/paid-users.procedures';
import { InvoicesProcedures } from './billing';
import { ReportsRouter } from './reports/reports.router';
import { AdminMiddleware } from './admin.middleware';

@Router({
  alias: 'admin',
  nested: {
    users: { procedures: UsersProcedures, nested: { paid: PaidUsersProcedures } },
    billing: { invoices: InvoicesProcedures },
    reports: ReportsRouter,
  },
})
@UseMiddlewares(AdminMiddleware)
export class AdminRouter {
  @Query({ output: z.boolean() })
  isAdmin() {
    return true;
  }
}
