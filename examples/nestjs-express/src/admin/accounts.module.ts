import { Module } from '@nestjs/common';
import { UserService } from '../user.service';
import { AccountsMiddleware, RenameMiddleware } from './accounts.middleware';
import { AccountsProcedures } from './accounts.procedures';

@Module({
  providers: [
    AccountsProcedures,
    AccountsMiddleware,
    RenameMiddleware,
    UserService,
  ],
})
export class AccountsModule {}
