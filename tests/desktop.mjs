import { chromium } from "playwright-core";
import { spawn, execFileSync } from "node:child_process";
import assert from "node:assert/strict";
import {
  mkdtempSync,
  mkdirSync,
  writeFileSync,
  readFileSync,
  existsSync,
} from "node:fs";
import { rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { once } from "node:events";

const temp = mkdtempSync(join(tmpdir(), "shredr-e2e-"));
const root = join(temp, "projects"),
  profile = join(temp, "profile");
const cache = (name) => join(root, name, "__pycache__");
for (const project of ["alpha", "beta"]) {
  mkdirSync(cache(project), { recursive: true });
  writeFileSync(join(root, project, "requirements.txt"), "");
  writeFileSync(join(cache(project), "sample.pyc"), "abc");
}
const app = spawn(resolve("target/debug/Shredr.exe"), [], {
  windowsHide: true,
  env: {
    ...process.env,
    SHREDR_TEST_PROFILE: "1",
    WEBVIEW2_USER_DATA_FOLDER: profile,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=0",
  },
});
const exited = once(app, "exit");
let browser;
async function connect() {
  for (let n = 0; n < 100; n++) {
    if (app.exitCode !== null) throw Error("Desktop exited early");
    const file = join(profile, "EBWebView", "DevToolsActivePort");
    if (existsSync(file)) {
      const port = Number(readFileSync(file, "utf8").split("\n")[0]);
      if (port)
        return chromium.connectOverCDP("http://127.0.0.1:" + port, {
          timeout: 10000,
        });
    }
    await delay(150);
  }
  throw Error("No WebView2 test endpoint");
}
function answer(yes) {
  execFileSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      [
        '$ErrorActionPreference="Stop"; Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes',
        `Add-Type -Name Dialog -Namespace Test -MemberDefinition '[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, int id, IntPtr param);'`,
        "$el=[System.Windows.Automation.AutomationElement]",
        "$scope=[System.Windows.Automation.TreeScope]",
        "$proc=[System.Windows.Automation.PropertyCondition]::new($el::ProcessIdProperty,[int]$env:TEST_PID)",
        "for($i=0;$i -lt 50;$i++){",
        "foreach($w in $el::RootElement.FindAll($scope::Children,$proc)){",
        'if($w.Current.Name -ne "Confirm cleanup"){continue}',
        "$all=$w.FindAll($scope::Descendants,[System.Windows.Automation.Condition]::TrueCondition)",
        '$names=($all | ForEach-Object {$_.Current.Name}) -join " "',
        "if(!$names.Contains($env:TEST_ROOT)){continue}",
        "foreach($b in $all){if($b.Current.AutomationId -eq $env:TEST_ID){if([Test.Dialog]::PostMessage($w.Current.NativeWindowHandle,273,[int]$env:TEST_ID,[IntPtr]::Zero)){exit 0}}}",
        "}",
        "Start-Sleep -Milliseconds 150",
        "}",
        'throw "No matching test confirmation button"',
      ].join("\n"),
    ],
    {
      windowsHide: true,
      timeout: 18000,
      env: {
        ...process.env,
        TEST_ROOT: root,
        TEST_PID: String(app.pid),
        TEST_ID: yes ? "6" : "7",
      },
    },
  );
}
try {
  browser = await connect();
  const context = browser.contexts()[0];
  const page =
    context.pages()[0] ||
    (await context.waitForEvent("page", { timeout: 10000 }));
  page.setDefaultTimeout(9000);
  const button = (name) => page.getByRole("button", { name, exact: true });
  await page.getByLabel("Scan folder").fill(root);
  const firstScan = Date.now();
  await button("Start scan").click();
  await page.locator(".row").first().waitFor();
  console.log("First visible row", Date.now() - firstScan, "ms");
  await button("Rescan").waitFor();
  console.log("Stable results", Date.now() - firstScan, "ms");
  await button("Unknown 2").click();
  await button("Active 0").click();
  await page.getByText("No projects match these filters.").waitFor();
  await button("All 2").click();
  await page.reload();
  await page.getByText("Saved preview", { exact: false }).waitFor();
  assert.ok(
    await page
      .getByLabel("Select safe artifacts in matching projects")
      .isDisabled(),
  );
  await button("Rescan").click();
  await page.getByText("2 reused", { exact: true }).waitFor();

  await page.getByText("0 changed", { exact: true }).waitFor();
  await button("Full scan").click();
  await page.locator(".report-meta").waitFor();
  assert.equal(await page.getByText("2 reused", { exact: true }).count(), 0);
  await page.getByText("0 changed", { exact: true }).waitFor();
  console.log(
    "Project Radar, saved preview, incremental and full rescans passed",
  );
  await page.getByLabel("Select safe artifacts in matching projects").check();
  await page.getByLabel("Scan folder").fill(join(root, "missing"));
  assert.ok(await button("Review selection").isDisabled());
  assert.ok(
    await page
      .getByLabel("Select safe artifacts in matching projects")
      .isDisabled(),
  );
  await button("Rescan").click();
  await page.getByRole("alert").waitFor();
  assert.ok(await button("Review selection").isDisabled());
  await button("Return to report").click();
  assert.equal(await page.getByLabel("Scan folder").inputValue(), root);
  assert.ok(await button("Review selection").isEnabled());
  console.log("Root mismatch and recovery passed");
  await page.getByPlaceholder("Search projects").fill("alpha");
  await button("Review selection").click();
  const review = page.getByRole("dialog");
  await review
    .getByText("2 selected across 2 projects", { exact: false })
    .waitFor();
  await review.getByText(join(root, "beta"), { exact: true }).waitFor();
  await review.getByText("OBSERVED", { exact: true }).first().waitFor();
  await review.getByText("UNVERIFIED", { exact: true }).first().waitFor();
  console.log("Scan, evidence, selection and hidden projects passed");
  const move = button("Move to Recycle Bin…");
  await move.click();
  answer(false);
  await review.getByText("Cleanup cancelled.").waitFor();
  assert.ok(existsSync(cache("alpha")));
  console.log("Native cancellation passed");
  writeFileSync(join(cache("beta"), "local.ts"), "keep");
  await move.click();
  answer(true);
  await page.getByText("1 of 2 moved", { exact: false }).waitFor();
  assert.ok(!existsSync(cache("alpha")));
  assert.equal(readFileSync(join(cache("beta"), "local.ts"), "utf8"), "keep");
  await button("Scan again").click();
  await button("Rescan").waitFor();
  assert.ok(
    await page
      .getByLabel("Select safe artifacts in matching projects")
      .isDisabled(),
  );
  console.log("Partial cleanup and rescan passed");
  execFileSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      [
        '$ErrorActionPreference="Stop"',
        "$bin=(New-Object -ComObject Shell.Application).Namespace(10)",
        "foreach($item in $bin.Items()){",
        'if($item.Name -eq "__pycache__" -and $bin.GetDetailsOf($item,1) -eq $env:FIXTURE_PARENT){',
        '$item.InvokeVerb("undelete")',
        "for($i=0;$i -lt 50;$i++){if(Test-Path -LiteralPath $env:FIXTURE_FILE){exit 0};Start-Sleep -Milliseconds 100}",
        "}",
        "}",
        'throw "Test fixture was not restored"',
      ].join("\n"),
    ],
    {
      windowsHide: true,
      timeout: 14000,
      env: {
        ...process.env,
        FIXTURE_PARENT: join(root, "alpha"),
        FIXTURE_FILE: join(cache("alpha"), "sample.pyc"),
      },
    },
  );
  assert.equal(readFileSync(join(cache("alpha"), "sample.pyc"), "utf8"), "abc");
  console.log("Recycle Bin restore passed");
} finally {
  if (browser) await browser.close();
  if (app.exitCode === null) app.kill();
  await exited;
  await delay(1800);
  await rm(temp, {
    recursive: true,
    force: true,
    maxRetries: 12,
    retryDelay: 200,
  });
}
