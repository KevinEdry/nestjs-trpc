import { Router } from 'nestjs-trpc';
import { PaidUsersProcedures } from './paid-users.procedures';

@Router({ alias: 'admin', nested: { 'paid-users': PaidUsersProcedures, "it's": { 'a"b': PaidUsersProcedures } } })
export class AdminRouter {}
