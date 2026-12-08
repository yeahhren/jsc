import { renderHeadless, Column, Row, Text, Button, Box, Modifier, remember, mutableStateOf, Arrangement, Alignment, LazyColumn, TextField, Color } from "overture/ui";

function Counter() {
  const count = remember(() => mutableStateOf(0));
  return (
    <Column modifier={Modifier.fillMaxSize().padding(16)} verticalArrangement={Arrangement.spacedBy(8)}>
      <Text>Count: {count.value}</Text>
      <Row modifier={Modifier.fillMaxWidth()} horizontalArrangement={Arrangement.SpaceBetween}>
        <Button onClick={() => count.value++}>Increment</Button>
        <Button onClick={() => (count.value = 0)}>Reset</Button>
      </Row>
      <Box modifier={Modifier.size(40).background(Color.Red)} />
    </Column>
  );
}

const app = renderHeadless(<Counter />, { width: 400, height: 300 });
console.log(app.dump());
app.clickText("Increment");
app.clickText("Increment");
console.log(app.findText("Count: 2") ? "count=2" : "FAIL count");
app.clickText("Reset");
console.log(app.findText("Count: 0") ? "reset ok" : "FAIL reset");
console.log(app.ops().filter((o) => o.startsWith("text")).join("\n"));

function Form() {
  const v = remember(() => mutableStateOf("hi"));
  return (
    <Column modifier={Modifier.padding(8)}>
      <TextField value={v.value} onValueChange={(s: string) => (v.value = s)} />
      <Text>{"echo:" + v.value}</Text>
    </Column>
  );
}
const f = renderHeadless(<Form />, { width: 300, height: 200 });
const tf = f.find((n: any) => n.mods.some((m: any) => m.t === "focus"));
f.click(tf.rect.x + 250, tf.rect.y + 10);
f.text("!");
f.keyDown("Backspace");
f.text("yo");
f.frame();
console.log(f.findText("echo:hiyo") ? "typing ok" : "FAIL typing " + f.dump());
f.dispose();

const items = Array.from({ length: 1000 }, (_, i) => "item " + i);
const lazy = renderHeadless(
  <LazyColumn modifier={Modifier.fillMaxSize()} items={items} itemContent={(s: string) => <Text>{s}</Text>} />,
  { width: 200, height: 300 },
);
lazy.frame();
const rendered = lazy.find((n: any) => n.kind === "column").children.length;
console.log("lazy rendered", rendered < 60 ? "few" : "many " + rendered);
lazy.wheel(50, 50, 0, -2000);
lazy.frame();
lazy.frame();
console.log(lazy.findText("item 0") ? "FAIL still item 0" : "scrolled");

app.dispose();
lazy.dispose();
