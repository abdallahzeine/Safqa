import type { CommandOutput } from '../api/contracts';
import type { Strings } from '../i18n/types';

type Failure = Pick<CommandOutput<'failure_log_list'>[number], 'kind' | 'code'>;

export function failureLogSentence({ kind, code }: Failure, t: Strings): string {
  const messages: Partial<Record<string, Partial<Record<string, string>>>> = t.failureLog.messages;
  const byCode = Object.hasOwn(messages, kind) ? messages[kind] : undefined;
  return byCode && Object.hasOwn(byCode, code) ? byCode[code] ?? code : code;
}
