import { test, expect } from '@playwright/test';

async function preparePage(page) {
  await page.addInitScript(() => {
    const NativeWorker = window.Worker;
    window.__morrowWorkers = [];
    window.Worker = class RecordingWorker extends NativeWorker {
      constructor(url, options) {
        super(url, options);
        window.__morrowWorkers.push(String(url));
      }
    };
  });
  await page.route('https://api.github.com/**', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: '[]' }),
  );
}

async function openPlayground(page) {
  await page.goto('/#/playground');
  await expect(page.locator('#playground-run')).toBeEnabled({ timeout: 25000 });
  await expect(page.locator('#playground-loading')).toHaveCount(0);
  await expect(page.locator('.monaco-editor')).toHaveCount(1);
}

async function replaceEditor(page, source) {
  await page.evaluate((value) => {
    const monaco = window.__morrowMonaco || window.monaco;
    const models = monaco && monaco.editor ? monaco.editor.getModels() : [];
    if (!models.length) throw new Error('The Monaco editor model is not ready.');
    models[0].setValue(value);
  }, source);
}

async function runAndWait(page, expectedStatus) {
  await page.locator('#playground-run').click();
  await expect(page.locator('#playground-status')).toHaveText(expectedStatus, { timeout: 25000 });
}

test.beforeEach(async ({ page }) => {
  await preparePage(page);
});

test('playground loads Monaco and runs with the worker, VM, interpreter and native C engine', async ({ page }) => {
  const pageErrors = [];
  page.on('pageerror', (error) => pageErrors.push(error.message));
  await openPlayground(page);

  expect(await page.locator('#playground-example option').count()).toBeGreaterThanOrEqual(29);
  await expect(page.locator('#playground-example')).toHaveValue('hello');
  await expect(page.locator('#playground-engine')).toHaveValue('vm');
  await expect(page.locator('#playground-note')).toContainText('Bytecode VM');

  // Execution uses a worker and WebAssembly, not a main-thread compiler.
  const workers = await page.evaluate(() => window.__morrowWorkers || []);
  expect(workers.some((url) => url.includes('assets/morrow-worker.js'))).toBe(true);
  expect(await page.evaluate(() => typeof window.MorrowWasm)).toBe('undefined');
  expect(await page.evaluate(() => typeof window.morrowWorker)).toBe('undefined');

  // Monaco applies several token colors to the Morrow example.
  const tokenColors = await page.evaluate(() => {
    const colors = new Set();
    document.querySelectorAll('.monaco-editor .view-lines span').forEach((element) => {
      if (element.textContent && element.textContent.trim()) colors.add(getComputedStyle(element).color);
    });
    return [...colors];
  });
  expect(tokenColors.length).toBeGreaterThan(3);

  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('Hello from Morrow!');

  await page.locator('#playground-engine').selectOption('interpreter');
  await expect(page.locator('#playground-note')).toContainText('Interpreter');
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('Hello from Morrow!');

  await page.locator('#playground-engine').selectOption('native');
  await expect(page.locator('#playground-note')).toContainText('Native C output');
  await runAndWait(page, 'C generated');
  const cSource = await page.locator('#playground-output-code').textContent();
  expect(cSource).toContain('int main(');
  expect(cSource).toContain('Hello from Morrow!');

  expect(pageErrors).toEqual([]);
});

test('temporary edits persist across example and route switches, and Reset restores the example', async ({ page }) => {
  await openPlayground(page);
  const edited = 'fn main() {\n    print("edited in browser")\n}\n';
  await replaceEditor(page, edited);
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('edited in browser');
  await expect(page.locator('#playground-reset')).toBeEnabled();

  await page.locator('#playground-example').selectOption('fizzbuzz');
  await expect(page.locator('#playground-output-code')).toContainText('Loaded examples/fizzbuzz.morrow');
  await expect(page.locator('#playground-reset')).toBeDisabled();

  await page.locator('#playground-example').selectOption('hello');
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('edited in browser');

  await page.locator('.site-nav a[data-route="docs"]').click();
  await expect(page.locator('#main h1')).toBeVisible();
  await page.locator('.site-nav a[data-route="playground"]').click();
  await expect(page.locator('#playground-run')).toBeEnabled({ timeout: 25000 });
  await expect(page.locator('#playground-example')).toHaveValue('hello');
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('edited in browser');

  await page.locator('#playground-reset').click();
  await expect(page.locator('#playground-output-code')).toContainText('Restored examples/hello.morrow');
  await expect(page.locator('#playground-reset')).toBeDisabled();
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('Hello from Morrow!');
});

test('edits clear on reload', async ({ page }) => {
  await openPlayground(page);
  await replaceEditor(page, 'fn main() {\n    print("reload should remove this")\n}\n');
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('reload should remove this');

  await page.reload();
  await expect(page.locator('#playground-run')).toBeEnabled({ timeout: 25000 });
  await expect(page.locator('#playground-example')).toHaveValue('hello');
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('Hello from Morrow!');
});

test('tests, compile errors and Ctrl+Enter run the editor content', async ({ page }) => {
  await openPlayground(page);
  await page.locator('#playground-example').selectOption('tests');
  await expect(page.locator('#playground-output-code')).toContainText('Loaded examples/tests.morrow');
  await runAndWait(page, 'tests passed');
  const testOutput = await page.locator('#playground-output-code').textContent();
  expect(testOutput).toContain('running 2 test(s)');
  expect(testOutput).toContain('2 passed');

  await replaceEditor(page, 'fn main( {');
  await runAndWait(page, 'compile error');
  await expect(page.locator('#playground-output-code')).toContainText('error[P0002]');
  await expect(page.locator('#playground-output')).toHaveClass(/error/);

  await replaceEditor(page, 'fn main() {\n    print("shortcut works")\n}\n');
  await page.locator('.monaco-editor .view-lines').click();
  await page.keyboard.press('Control+Enter');
  await expect(page.locator('#playground-status')).toHaveText('ok', { timeout: 25000 });
  await expect(page.locator('#playground-output-code')).toHaveText('shortcut works');
});

test('docs code blocks are highlighted and the home call to action opens the playground', async ({ page }) => {
  await page.goto('/#/');
  await expect(page.locator('.hero a[href="#/playground"]').first()).toBeVisible();
  await page.locator('.hero a[href="#/playground"]').first().click();
  await expect(page).toHaveURL(/#\/playground$/);
  await expect(page.locator('.site-nav a[data-route="playground"]')).toHaveClass(/active/);
  await expect(page.locator('#playground-run')).toBeEnabled({ timeout: 25000 });

  await page.goto('/#/docs/spec/01-syntax');
  await expect(page.locator('pre code.language-morrow').first()).toBeVisible();
  await expect(page.locator('pre code.language-morrow .tok-kw').first()).toBeVisible();
  expect(await page.locator('pre code.language-morrow .tok-kw').count()).toBeGreaterThan(50);
  expect(await page.locator('pre code.language-morrow .tok-str').count()).toBeGreaterThan(5);
  const keywordTexts = await page.locator('pre code.language-morrow .tok-kw').allTextContents();
  expect(keywordTexts).toContain('fn');
});

test('mobile viewport has no horizontal overflow and can run an example', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openPlayground(page);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(1);
  await runAndWait(page, 'ok');
  await expect(page.locator('#playground-output-code')).toHaveText('Hello from Morrow!');
});
