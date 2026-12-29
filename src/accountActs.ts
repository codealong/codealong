// What the main window's usage bar, its notices and Settings ask for an account (App.tsx):
// opening config.toml, signing an account in, turning training off for one, using one of its
// limit resets or letting it expire, and updating its command line. Each says how it went in a toast: the card it was asked from has gone by the time
// it's done.

import { fixPrivacy, letResetExpire, openConfig, spendReset, stopTraining, updateCli } from './api';
import { HARNESS_WORD } from './harness';
import * as menus from './menus';
import { errorText, reportHow, type Report } from './report';
import { afterFix, afterStop, fixSuccessMessage } from './training';
import type { Harness } from './types';

/** `track` shows that work is under way while it takes a moment. */
export function accountActsOf({ report, track }: { report: Report; track: <T>(label: string, work: Promise<T>) => Promise<T> }) {
  const editConfig = () => {
    openConfig().catch((e: unknown) => report.error(String(e)));
  };
  const startSignIn = (account: string) => {
    menus.signInTo(account).then(report.info, (e: unknown) => report.error(String(e)));
  };
  // The card it was asked from has gone by the time it's done, so how it went is a toast.
  const turnOffTraining = (account: string) => {
    track(`Turning off training for ${account}…`, stopTraining(account)).then(
      (after) => {
        const why = afterStop(after);
        reportHow(report, why ?? `Training is off for ${account}.`, !!why);
      },
      (e: unknown) => report.error(errorText(e)),
    );
  };
  const fixAccountPrivacy = (account: string) => {
    track(`Applying privacy settings for ${account}…`, fixPrivacy(account)).then(
      (after) => {
        const why = afterFix(after);
        reportHow(report, why ?? fixSuccessMessage(after), !!why);
      },
      (e: unknown) => report.error(errorText(e)),
    );
  };
  const resetLimits = (account: string, credit?: string) => {
    track(`Resetting ${account}’s limits…`, spendReset(account, credit)).then(
      (used) => reportHow(report, used.message, !used.reset),
      (e: unknown) => report.error(errorText(e)),
    );
  };
  const letExpire = (account: string, credit: string) => {
    const say = (e: unknown) => report.error(errorText(e));
    const undo = () => void letResetExpire(account, credit, false).catch(say);
    letResetExpire(account, credit, true).then(() => report.undo?.({ message: `${account}’s limit reset will expire unused.`, icon: 'history', undo }), say);
  };
  const updateCommandLine = (account: string, harness: Harness) => {
    track(`Updating ${HARNESS_WORD[harness]}…`, updateCli(account)).then(report.info, (e: unknown) => report.error(errorText(e)));
  };
  return { editConfig, startSignIn, turnOffTraining, fixAccountPrivacy, resetLimits, letExpire, updateCommandLine };
}
