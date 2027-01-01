// Run with Node and Playwright, using a temporary context for local, offline files only.
const {chromium} = require("playwright");
const {pathToFileURL} = require("node:url");
const fs = require("node:fs/promises");
const path = require("node:path");
const assert = require("node:assert/strict");

async function verify(browser, file, out) {
  const ctx = await browser.newContext({ viewport: {width:1440, height:950}, offline:true, locale:"zh-CN" });
  const page = await ctx.newPage();
  page.setDefaultTimeout(7500);
  const errors = [];
  page.on("pageerror", e=>errors.push(e.message));
  page.on("request", r=>{if (/^https?:/i.test(r.url())) errors.push(r.url());});
  await page.goto(pathToFileURL(file).href);
  const tabs = page.locator("nav button");
  const count = await tabs.count();
  assert.equal(count, 12);
  let pins = 0;
  for (let i=0;i<count-1;i++){
    await tabs.nth(i).click();
    await page.waitForFunction(k => document.querySelectorAll('nav button')[k].ariaCurrent === "true",i);
    const src = await page.locator('#screen').evaluate(async el => {
      await el.decode(); return [el.naturalWidth,el.naturalHeight];
    });
    assert.deepEqual(src,[1440,900]);
    const markers = page.locator('#pins button');
    assert.equal(await markers.count(),4);
    for(let k=0;k<4;k++){
      await markers.nth(k).click();
      assert.equal(await page.locator('#steps button').nth(k).getAttribute('aria-pressed'), "true");
      pins++;
    }
    await page.locator('#labels').click();
    assert(await markers.first().isHidden());
    await page.locator('#steps button').first().click();
    assert(await markers.first().isVisible());
    if (i===1) {
      await page.locator('#full').click();
      assert(await page.locator('#box').isVisible());
      await page.keyboard.press("Escape");
      assert(await page.locator('#box').isHidden());
      await page.screenshot({path:path.join(out,'guide-desktop.png')});
    }
  }
  await page.locator('#more').click();
  await page.waitForFunction(() => document.querySelector('#movie').duration>140 && !document.querySelector('#movie').hidden);
  const chapters = page.locator('.chapter');
  const n = await chapters.count();
  assert.equal(n,17);
  for (let i=0;i<n;i++) {
    await chapters.nth(i).click();
    await page.waitForFunction(k=>{
      const v=document.querySelector('#movie');
      const c=document.querySelectorAll('.chapter')[k];
      return !v.paused && v.readyState>=2 && !v.seeking && c.getAttribute('aria-pressed')==="true" &&
          document.querySelector('#caption').innerText.trim().length>4;
    },i);
  }
  await page.screenshot({path:path.join(out,'guide-video.png')});
  await page.locator('#more').click();
  await page.waitForFunction(() => document.querySelector('#movie').paused && document.querySelector('#movie').hidden);
  for (const width of [1920,1366,1280,1024,768,430,360]) {
    await page.setViewportSize({width,height:850});
    const overflow=await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth);
    assert(overflow<=1, width+" page spills by "+overflow);
    const clipped=await page.locator("nav button").evaluateAll(nodes=>nodes.filter(x=>x.scrollWidth>x.clientWidth+1).map(x=>x.textContent));
    assert.deepEqual(clipped,[], "clipped navigation at "+width+" "+clipped.join(","));
    if(width===430) await page.screenshot({path:path.join(out,'guide-phone.png'),fullPage:true});
  }
  assert.deepEqual(errors,[]);
  console.log("Guide OK:",pins,"pins,",n,"chapters, video playback, 7 widths,",file);
  await ctx.close();
}
(async()=>{
  const file = path.resolve(process.argv[2] || "dist/UW-Vision-Studio/操作图解.html");
  const out = path.resolve(process.argv[3] || "out/guide");
  await fs.mkdir(out, {recursive:true});
  const browser=await chromium.launch({channel:process.env.UW_BROWSER || "msedge",headless:true});
  try { await verify(browser,file,out); }
  finally { await browser.close(); }
})().catch(e=>{console.error(e); process.exitCode=1;});
