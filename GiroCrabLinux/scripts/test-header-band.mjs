import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

// Kopfband (HeaderBand.swift, ReadableColor.bandFill): colour, tone and contrast of the header band
const source = readFileSync(new URL("../qml/HeaderBand.qml", import.meta.url), "utf8");
function bodyAfter(marker) {
    assert.ok(source.includes(marker), marker);
    const start = source.indexOf("{", source.indexOf(marker));
    let depth = 1, end = start + 1;
    for (; depth && end < source.length; end++) {
        if (source[end] === "{") depth++;
        if (source[end] === "}") depth--;
    }
    assert.equal(depth, 0);
    return source.slice(start + 1, end - 1);
}
function fn(signature) { return `function ${signature} {${bodyAfter(`function ${signature}`)}}`; }
// the `texts` table as written in the file
const texts = source.match(/readonly property var texts: (\(\{[\s\S]*?\}\))/)[1];
const shades = { headerBand: ["#F6F8FA", "#1D2636"], accent: ["#2563EB", "#60A5FA"], loan: ["#64748B", "#94A3B8"], negative: ["#B91C1C", "#F87171"], warning: ["#B45309", "#F59E0B"] };
const store = { headerBandColor: "" };
const ctx = { store, Theme: { shade: (name, dark) => shades[name][dark ? 1 : 0] } };
vm.createContext(ctx);
vm.runInContext(`var texts = ${texts};
${["normalized(h)", "resolve(flag, stored)", "choose(h)", "readable(fg, bg, darkBand, minContrast)", "isDark(h, appDark)", "fill(h, appDark)", "bandTexts(darkBand)", "rgb(h)", "luminance(h)",
   "contrast(a, b)", "hexString(c)", "hsl(c)", "rgbFromHSL(h, s, l)", "bandFill(h, darkBand, minContrast)"].map(fn).join("\n")}`, ctx);

// the picker's colours as written in HeaderBand.presets (Standard "" left out)
const presets = [...source.matchAll(/hex: "(#[0-9A-F]{6})"/g)].map(m => m[1]);

test("the picker offers the Mac's presets (HeaderBand.swift)", () => {
    assert.deepEqual(presets, ["#52627A", "#3F4651", "#2F6670", "#3E6152", "#5B4A6B", "#DDE1E6"]);
});

test("a stored colour is read as #RRGGBB, anything else as the style's band", () => {
    assert.equal(ctx.normalized("#52627a"), "#52627A");
    assert.equal(ctx.normalized("2f6670"), "#2F6670");
    assert.equal(ctx.normalized(""), "");
    assert.equal(ctx.normalized("blau"), "");
    assert.equal(ctx.normalized("#12345"), "");
});

test("the launch colour wins over the stored one, an invalid one falls back to the style's band", () => {
    assert.equal(ctx.resolve("", "#3f4651"), "#3F4651");
    assert.equal(ctx.resolve("#2f6670", "#3F4651"), "#2F6670");
    assert.equal(ctx.resolve("", ""), "");
    assert.equal(ctx.resolve("", "kein"), "");
    assert.equal(ctx.resolve("kaputt", "#3F4651"), "");
});

test("accent, loan grey and red reach 4.5:1 on every band they are drawn on", () => {
    const cases = [...presets.map(h => [h, false]), ...presets.map(h => [h, true]), ["", false], ["", true], ["#FFFFFF", true]];
    for (const [h, appDark] of cases) {
        const dark = ctx.isDark(h, appDark), fill = ctx.fill(h, appDark);
        for (const name of ["accent", "loan", "negative"]) {
            const c = ctx.readable(shades[name][dark ? 1 : 0], fill, dark);
            assert.ok(ctx.contrast(c, fill) >= 4.5, `${name} ${c} on ${fill} (${h || "Standard"})`);
        }
    }
});

test("the budget bar's yellow reaches 3:1 and its red 4.5:1 on every band (CodeRabbit #2984)", () => {
    const cases = [...presets.map(h => [h, false]), ...presets.map(h => [h, true]), ["", false], ["", true]];
    for (const [h, appDark] of cases) {
        const dark = ctx.isDark(h, appDark), fill = ctx.fill(h, appDark);
        const warning = ctx.readable(shades.warning[dark ? 1 : 0], fill, dark, 3);
        assert.ok(ctx.contrast(warning, fill) >= 3, `warning ${warning} on ${fill} (${h || "Standard"})`);
        const negative = ctx.readable(shades.negative[dark ? 1 : 0], fill, dark);
        assert.ok(ctx.contrast(negative, fill) >= 4.5, `negative ${negative} on ${fill}`);
    }
});

test("the picker stores a preset, a dialog colour as #RRGGBB, and clears the setting for Standard", () => {
    ctx.choose("#2F6670");
    assert.equal(store.headerBandColor, "#2F6670");
    // ColorDialog.selectedColor: components 0…1, written like the presets
    ctx.choose(ctx.hexString([63 / 255, 70 / 255, 81 / 255]));
    assert.equal(store.headerBandColor, "#3F4651");
    ctx.choose("");
    assert.equal(store.headerBandColor, "");
    assert.equal(ctx.resolve("", store.headerBandColor), "");
});

test("the dark presets get light text, Hellgrau dark text, the style's band follows the appearance", () => {
    for (const h of presets.slice(0, 5)) assert.equal(ctx.isDark(h, false), true, h);
    assert.equal(ctx.isDark("#DDE1E6", true), false);
    assert.equal(ctx.isDark("", false), false);
    assert.equal(ctx.isDark("", true), true);
});

test("every band text reaches 4.5:1 on every preset and on the style's band in both modes", () => {
    const cases = [...presets.map(h => [h, false]), ...presets.map(h => [h, true]), ["", false], ["", true]];
    for (const [h, appDark] of cases) {
        const fill = ctx.fill(h, appDark);
        for (const t of ctx.bandTexts(ctx.isDark(h, appDark)))
            assert.ok(ctx.contrast(t, fill) >= 4.5, `${t} on ${fill} (${h || "Standard"}, ${appDark ? "dunkel" : "hell"})`);
    }
});

test("a colour that already reads is kept, one that does not only moves its lightness", () => {
    assert.equal(ctx.bandFill("#3F4651", true), "#3F4651");
    // a mid grey under light text: darker, hue and saturation unchanged
    const moved = ctx.bandFill("#808890", true);
    const before = ctx.hsl(ctx.rgb("#808890")), after = ctx.hsl(ctx.rgb(moved));
    assert.ok(after[2] < before[2], moved);
    assert.ok(Math.abs(after[0] - before[0]) < 0.02 && Math.abs(after[1] - before[1]) < 0.05, moved);
});

test("WCAG figures match the reference values", () => {
    assert.ok(Math.abs(ctx.contrast("#000000", "#FFFFFF") - 21) < 1e-9);
    assert.equal(ctx.luminance("#FFFFFF"), 1);
    assert.equal(ctx.hexString(ctx.rgbFromHSL(...ctx.hsl(ctx.rgb("#2F6670")))), "#2F6670");
});
