import { Query, Router } from 'nestjs-trpc';
import { z } from 'zod';

@Router({ alias: 'reports' })
export class ReportsRouter {
  @Query({ output: z.string() })
  summary() {
    return '';
  }
}
