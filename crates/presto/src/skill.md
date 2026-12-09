---
name: presto
description: Write, run and debug Maestro-compatible UI flows on Android, iOS simulators and web pages (Chrome) with the presto CLI. Use when asked to test an app or a web page end to end, write a Maestro flow, or find out why a flow fails.
---

# presto

presto runs Maestro flows (YAML) on an Android device or emulator, an iOS simulator
(`--platform ios`) or a web page in Chrome (`--platform web`), fast. It reads the same flow files
as `maestro test`. A web flow names its page with `url: https://...` instead of `appId:`.

## Run

```sh
presto devices                     # what is connected
presto test flows/                 # every flow in a folder (config.yaml is honoured)
presto test login.yaml -e USER=me  # variables, visible as ${USER}
presto test flows/ --format junit --output report.xml
presto test flows/ --video         # a video of every flow in the debug output folder
presto lint flows/                 # check flows without a device
presto --platform web test web/    # web flows in a headless Chrome (--headed to watch)
```

Exit status: 0 all passed, 1 a flow failed, 2 the run could not start.

## Look at the device

```sh
presto hierarchy     # what is on screen: class, bounds, "text", #id, clickable
presto screenshot    # screenshot.png
```

Use the labels and ids `presto hierarchy` prints in selectors. `presto mcp` serves the same
over the Model Context Protocol (tools: look, run, screenshot).

## Write a flow

```yaml
appId: com.example.app
---
- launchApp:
    clearState: true
- tapOn: Sign in                 # text: a case-insensitive regex over the whole label
- tapOn:
    id: email                    # resource id, or the part after the /
- inputText: ${USER}
- assertVisible: Welcome
- scrollUntilVisible:
    element: Settings
- runFlow:
    when:
      visible: Allow
    commands:
      - tapOn: Allow
```

Also: `back`, `pressKey`, `swipe`, `eraseText`, `hideKeyboard`, `extendedWaitUntil`,
`assertNotVisible`, `assertTrue`, `copyTextFrom`, `pasteText`, `setClipboard`, `takeScreenshot`,
`runScript` / `evalScript` (JavaScript, with `http`, `faker` and `require`), `repeat`, `retry`,
`openLink`, `setLocation`, `setPermissions`, `setAirplaneMode`, `setDarkMode`, and
maestro-runner's `wait`, `runShell`, `dragAndDrop`, `openNotifications`, `acceptAlert`,
`dismissAlert`, and `runFlow` with `else`.

## When a flow fails

The error names the command and the element. Run `presto hierarchy` on the screen it stopped
on, compare the labels, and fix the selector (or wait for the element with
`extendedWaitUntil`). Failure screenshots go to the debug output folder.
