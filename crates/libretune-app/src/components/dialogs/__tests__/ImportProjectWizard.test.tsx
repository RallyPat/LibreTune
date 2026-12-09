import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import ImportProjectWizard from '../ImportProjectWizard';
import type { CurrentProject } from '../../../types/app';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invoke(cmd, args),
}));

const openDialog = vi.fn();
vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: (options?: unknown) => openDialog(options),
}));

// What `import_tunerstudio_project` returns: the imported project, not a path.
const imported: CurrentProject = {
  name: 'MX5',
  path: '/Users/me/Documents/LibreTuneProjects/MX5',
  signature: 'speeduino 202103',
  has_tune: true,
  tune_modified: false,
  connection: { port: '/dev/ttyUSB0', baud_rate: 115200, auto_connect: false },
};

beforeEach(() => {
  invoke.mockReset();
  openDialog.mockReset();
});

describe('ImportProjectWizard', () => {
  it('hands the imported project folder to the parent to open', async () => {
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'preview_tunerstudio_import') {
        return {
          project_name: 'MX5',
          ini_file: 'mainController.ini',
          has_tune: true,
          restore_point_count: 2,
          has_pc_variables: true,
          connection_port: null,
          connection_baud: null,
        };
      }
      if (cmd === 'import_tunerstudio_project') return imported;
      return undefined;
    });
    openDialog.mockResolvedValue('/Users/me/Downloads/MX5');
    const onImportComplete = vi.fn();

    render(<ImportProjectWizard isOpen onClose={() => {}} onImportComplete={onImportComplete} />);
    await userEvent.click(screen.getByText('Click to select a TS project folder'));
    await userEvent.click(await screen.findByRole('button', { name: 'Import Project' }));

    await waitFor(() => expect(onImportComplete).toHaveBeenCalledTimes(1));
    expect(invoke).toHaveBeenCalledWith('import_tunerstudio_project', {
      sourcePath: '/Users/me/Downloads/MX5',
    });
    // `open_project` takes the folder as a string; passing the whole
    // project object made it fail with "invalid type: map".
    expect(onImportComplete).toHaveBeenCalledWith(imported.path);
  });
});
