import { describe, expect, it, vi } from 'vitest';
import type { Reveal } from '../api';
import { dashboardHome, withDashboards } from './useDashboardsView';

describe('a dashboard asked for from elsewhere', () => {
  it('is shown in the Dashboards view, and every other reveal as the window shows it', () => {
    const rest = vi.fn();
    const show = vi.fn();
    const reveal = withDashboards(rest, show);
    reveal({ kind: 'dashboard', id: 'd-1', project: 'Atlas' });
    expect(show).toHaveBeenCalledWith('d-1', 'Atlas');
    expect(rest).not.toHaveBeenCalled();
    const schedule: Reveal = { kind: 'schedule', id: 's-1' };
    reveal(schedule);
    expect(rest).toHaveBeenCalledWith(schedule);
    expect(show).toHaveBeenCalledTimes(1);
  });

  it('shows in its own project, or under All projects while the window shows that or its project is gone', () => {
    const projects = ['Northwind', 'Atlas'];
    expect(dashboardHome('Northwind', 'Atlas', projects)).toBe('Atlas');
    expect(dashboardHome('Atlas', 'Atlas', projects)).toBe('Atlas');
    expect(dashboardHome('All projects', 'Atlas', projects)).toBe('All projects');
    expect(dashboardHome('Northwind', 'Kestrel', projects), 'a project renamed or gone since').toBe('All projects');
    expect(dashboardHome('Northwind', 'All projects', projects), 'one in All projects').toBe('All projects');
  });
});
