import type { Subagent } from './types';

/** Each subagent right after the one that started it, with how deep it is. */
export function nested(agents: Subagent[]): { agent: Subagent; depth: number }[] {
  const ids = new Set(agents.map((agent) => agent.id));
  const under = (parent: string | null, depth: number): { agent: Subagent; depth: number }[] =>
    agents
      .filter((agent) => (agent.parent && ids.has(agent.parent) ? agent.parent : null) === parent)
      .flatMap((agent) => [{ agent, depth }, ...under(agent.id, depth + 1)]);
  return under(null, 0);
}
