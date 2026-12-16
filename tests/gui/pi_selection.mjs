// Optional integration: Pi's actual fullscreen UI, no agent or provider.
const { ProcessTerminal, Text, TuiAltScreen } = await import(process.argv[2]);
const label = 'FLUX-PI-DRAG';
let copied = false;
const ui = new TuiAltScreen(new ProcessTerminal(), false, '/tmp', {
    copyOnSelect: true,
    copySelection: async text => {
        copied = text.trim() === label;
        return true;
    },
});
ui.addChild(new Text(Array(8).fill(label).join('\n'), 0, 0));
ui.start();
const timer = setInterval(() => {
    if (!ui.getScreenLines().some(line => line.includes(label))) return;
    clearInterval(timer);
    console.error('pi-selection-ready');
}, 40);
ui.addInputListener(data => {
    if (data !== 'q') return;
    const ok = copied && ui.hasActiveSelection() && ui.getActiveSelectionText().trim() === label;
    ui.stop();
    console.error(ok ? 'pi-selection-ok' : 'pi-selection-empty-or-wrong');
    process.exit(ok ? 0 : 1);
});
setTimeout(() => { ui.stop(); process.exit(2); }, 10000);
