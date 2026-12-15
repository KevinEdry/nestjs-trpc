import { Query } from 'nestjs-trpc';

export class UsersProcedures {
  @Query()
  list(): string {
    return 'staff';
  }
}
