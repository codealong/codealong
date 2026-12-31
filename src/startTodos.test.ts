import { describe, expect, it } from 'vitest';
import { startTodosOf } from './startTodos';
import * as fx from './testing/fixtures';

// The login waits on the schema, which waits on nothing; the totals are marked as waiting.
const schema = fx.todo({ id: 'schema', title: 'Settle the schema' });
const login = fx.todo({ id: 'login', title: 'Ship the login', dependsOn: ['schema'] });
const totals = fx.todo({ id: 'totals', title: 'Round the totals', waiting: { note: '', since: fx.NOW } });
const board = fx.board({ todos: [schema, login, totals] });
const ids = (l: { id: string }[]) => l.map((t) => t.id);

describe('the todos a new session is for', () => {
  it('says what they wait on that isn’t among them, and which are marked', () => {
    const one = startTodosOf(board, ['login', 'totals', 'gone']);
    expect([ids(one.forTodos), one.todo?.id, ids(one.waitsOn), ids(one.marked)]).toEqual([['login', 'totals'], 'login', ['schema'], ['totals']]);
    expect(startTodosOf(board, ['login', 'schema']).waitsOn).toEqual([]);
  });

  it('has none for a start on no todo, or before the board is read', () => {
    expect([startTodosOf(board, []).todo, startTodosOf(null, ['login']).todo]).toEqual([null, null]);
  });
});
