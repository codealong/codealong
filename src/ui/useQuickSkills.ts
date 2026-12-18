// Slash-skill lookup and repo-picking controller for the quick panel: detects `/skill` mentions
// at the start of the box, loads skills of the project's repos and accounts, moves the start
// worktree onto the skill's repo while it's named (restoring what was chosen before when cleared),
// and filters accounts to those whose agent reads the skill.

import { useEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { useLatest } from '../latest';
import { MAX_ROWS, repoKey, startLaneIn } from '../quick';
import { COMPOSE } from '../quickRows';
import { completed, mentionAt, mentionsIn, namedBy, repoLanes, skillLeftOutWords, skillOffers, skillRows, skillStart, type Mention, type SkillRow } from '../skills';
import type { Lane, StartOptions } from '../types';
import { useSkills } from '../useSkills';
import { REPO } from './pickerOptions';

export interface QuickSkillsArgs {
  text: string;
  textNow: RefObject<string>;
  caret: number;
  setCaret: (caret: number) => void;
  setText: (text: string) => void;
  input: RefObject<HTMLTextAreaElement | null>;
  todoIdsLength: number;
  deviceNow: string | null;
  listen: boolean;
  shown: boolean;
  lanes: Lane[];
  laneId: string | null;
  setLaneId: (laneId: string | null) => void;
  newWorktree: boolean;
  setNewWorktree: (v: boolean) => void;
  options: StartOptions | null;
  startOptionsNow: StartOptions | null;
  setActiveKey: (key: string | null) => void;
  setError: (error: string | null) => void;
}

export function useQuickSkills(args: QuickSkillsArgs) {
  const {
    text,
    textNow,
    caret,
    setCaret,
    setText,
    input,
    todoIdsLength,
    deviceNow,
    listen,
    shown,
    lanes,
    laneId,
    setLaneId,
    newWorktree,
    setNewWorktree,
    options,
    startOptionsNow,
    setActiveKey,
    setError,
  } = args;

  // A slash and a name being typed at the start of the text list the skills of the project's
  // repos on this Mac and the accounts' own; the skill it names whole is the one a start runs,
  // and a repo's is where. A todo's prompt is words, and another Mac's folders and accounts
  // aren't read from here.
  const mentions = useMemo(() => (todoIdsLength === 0 && !deviceNow && !listen ? mentionsIn(text) : []), [text, todoIdsLength, deviceNow, listen]);
  const typing: Mention | null = mentions.length > 0 ? mentionAt(text, Math.min(caret, text.length)) : null;
  const repos = useMemo(() => repoLanes(lanes), [lanes]);
  const repoPaths = useMemo(() => repos.map((l) => l.path), [repos]);
  const accountNames = useMemo(() => (options?.accounts ?? []).map((a) => a.name), [options?.accounts]);
  const listedSkills = useSkills(repoPaths, accountNames, shown && mentions.length > 0);
  const typingName = typing?.name ?? null;
  const skillsFound = useMemo(() => (typingName === null ? [] : skillRows(listedSkills, repos, typingName, false, MAX_ROWS)), [listedSkills, repos, typingName]);
  // The name that starts the text, when it's a skill of a repo or an account, with its rows (one
  // a repo that has it). A full stop that ends the sentence isn't in it (skills.ts `namedBy`).
  const named = useMemo(() => {
    const rowsFor = (name: string) => skillRows(listedSkills, repos, name, true, MAX_ROWS);
    for (const m of mentions) {
      const n = namedBy(m, (name) => rowsFor(name).length > 0);
      if (n) return { mention: n, rows: rowsFor(n.name) };
    }
    return null;
  }, [mentions, listedSkills, repos]);
  // The row picked says which repo's, for a skill several have; else the likeliest.
  const [skillKey, setSkillKey] = useState<string | null>(null);
  const skillNow = named ? (named.rows.find((r) => r.key === skillKey) ?? named.rows[0]) : null;
  // The list is the skills' while a name is typed or a skill of several repos waits on its repo;
  // what has a slash but names no skill ("/tmp is full") is words like any other.
  const choosing = !!named && named.rows.length > 1 && !named.rows.some((r) => r.key === skillKey);
  const slash = !!typing || !!skillNow;
  const skillsListed = typing ? skillsFound : choosing ? named.rows : [];
  // The session goes where new work in the skill's repo goes; what was chosen before comes back
  // when the skill's gone from the input. The worktree menu still changes it after.
  const skillNowKey = skillNow?.key ?? null;
  const beforeSkill = useRef<{ laneId: string | null; newWorktree: boolean; put: string; on: string | null } | null>(null);
  const lanesNow = useLatest(lanes);
  const laneIdNow = useLatest(laneId);
  const newWorktreeNow = useLatest(newWorktree);
  const skillLaneNow = useLatest(skillNow?.lane ?? null);
  const setLaneIdNow = useLatest(setLaneId);
  const deviceNowNow = useLatest(deviceNow);
  useEffect(() => {
    const repo = skillLaneNow.current;
    if (!skillNowKey || !repo) {
      // Only while the worktree is still the one the skill put there, on the machine it put it
      // on: an open that asks for a worktree, or one or a project you picked since
      // (`pickProject`), stays, and so does the repo a move to another machine kept, whose key
      // is the same there (machineLoad.ts `repoOnMachine`).
      if (beforeSkill.current && laneIdNow.current === beforeSkill.current.put && deviceNowNow.current === beforeSkill.current.on) {
        setLaneIdNow.current(beforeSkill.current.laneId);
        setNewWorktree(beforeSkill.current.newWorktree);
      }
      beforeSkill.current = null;
      return;
    }
    const to = skillStart(repo, lanesNow.current);
    // Where new work goes in its repo is the repo's own pick, which follows the place as a repo
    // picked in its menu does.
    const ofRepo = lanesNow.current.filter((l) => repoKey(l) === repoKey(to.lane));
    const put = !to.newWorktree && startLaneIn(ofRepo, false)?.id === to.lane.id ? `${REPO}${repoKey(to.lane)}` : to.lane.id;
    beforeSkill.current = { laneId: laneIdNow.current, newWorktree: newWorktreeNow.current, on: deviceNowNow.current, ...beforeSkill.current, put };
    setLaneIdNow.current(put);
    setNewWorktree(to.newWorktree);
  }, [skillNowKey, skillLaneNow, lanesNow, laneIdNow, newWorktreeNow, setLaneIdNow, setNewWorktree, deviceNowNow]);
  // Only accounts whose agent reads the skill are offered (asked 2026-10-04), and for an
  // account's own skill, only the accounts that have it.
  const optionsForStart = useMemo(
    () => (skillNow && startOptionsNow ? { ...startOptionsNow, accounts: startOptionsNow.accounts.filter((a) => skillOffers(skillNow, a)) } : startOptionsNow),
    [skillNow, startOptionsNow],
  );
  const skillLeftOut = skillNow && startOptionsNow ? skillLeftOutWords(skillNow, startOptionsNow.accounts) : null;

  /** Finishes the name as the row's skill, in its repo: what follows is the prompt, and ⏎ then
   *  starts the session. */
  const pickSkill = (r: SkillRow) => {
    const at = typing ?? mentionsIn(textNow.current).find((m) => m.name === r.skill.name);
    if (at) {
      const next = completed(textNow.current, at, r.skill);
      setText(next.text);
      setCaret(next.caret);
      window.requestAnimationFrame(() => {
        input.current?.focus();
        input.current?.setSelectionRange(next.caret, next.caret);
        // Focusing puts the old selection back for a moment, which the box reports.
        setCaret(next.caret);
      });
    }
    setSkillKey(r.key);
    setActiveKey(COMPOSE);
    setError(null);
  };

  return {
    typing,
    repos,
    listedSkills,
    skillNow,
    slash,
    skillsListed,
    beforeSkill,
    optionsForStart,
    skillLeftOut,
    pickSkill,
  };
}
