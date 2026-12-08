import {
  application, Column, Row, Box, Text, Button, OutlinedButton, TextField, Switch, Slider, Checkbox, Card, Divider, LazyColumn,
  LinearProgressIndicator, Modifier, Arrangement, Alignment, remember, mutableStateOf, MaterialTheme, darkColorScheme,
  animateFloatAsState, Color, RoundedCornerShape, Brush,
} from "overture/ui";

function App() {
  const count = remember(() => mutableStateOf(0));
  const name = remember(() => mutableStateOf("Overture"));
  const dark = remember(() => mutableStateOf(false));
  const volume = remember(() => mutableStateOf(0.4));
  const agree = remember(() => mutableStateOf(true));
  const pulse = animateFloatAsState(count.value % 2 === 0 ? 1 : 0.35);

  return (
    <MaterialTheme colorScheme={dark.value ? darkColorScheme() : undefined}>
      <Column modifier={Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).padding(24)} verticalArrangement={Arrangement.spacedBy(16)}>
        <Text variant="headlineMedium" fontWeight={700}>Hello, {name.value}</Text>
        <Row verticalAlignment={Alignment.CenterVertically} horizontalArrangement={Arrangement.spacedBy(12)}>
          <Button onClick={() => count.value++}>Clicked {count.value} times</Button>
          <OutlinedButton onClick={() => (count.value = 0)}>Reset</OutlinedButton>
          <Box modifier={Modifier.size(36).alpha(pulse.value).background(Brush.linearGradient([0xff7a18ff, 0xaf002dff], 45), RoundedCornerShape(18))} />
        </Row>
        <TextField value={name.value} onValueChange={(v: string) => (name.value = v)} placeholder="Your name" />
        <Card>
          <Row verticalAlignment={Alignment.CenterVertically} horizontalArrangement={Arrangement.spacedBy(12)}>
            <Switch checked={dark.value} onCheckedChange={(v: boolean) => (dark.value = v)} />
            <Text>Dark theme</Text>
            <Checkbox checked={agree.value} onCheckedChange={(v: boolean) => (agree.value = v)} />
            <Text>I agree</Text>
          </Row>
        </Card>
        <Slider value={volume.value} onValueChange={(v: number) => (volume.value = v)} />
        <LinearProgressIndicator progress={volume.value} />
        <Divider />
        <LazyColumn modifier={Modifier.weight(1).fillMaxWidth()} items={Array.from({ length: 5000 }, (_, i) => i)} spacing={4}
          itemContent={(i: number) => (
            <Row modifier={Modifier.fillMaxWidth().padding(8, 10)} horizontalArrangement={Arrangement.SpaceBetween}>
              <Text>Row {i}</Text>
              <Text color={MaterialTheme.colorScheme.outline}>#{i * 7}</Text>
            </Row>
          )} />
      </Column>
    </MaterialTheme>
  );
}

const win = application({ title: "Overture UI", width: 720, height: 760 }, <App />);
console.log("gpu:", win.gpu);
if (process.env.OVERTURE_UI_AUTOCLOSE) setTimeout(() => win.close(), Number(process.env.OVERTURE_UI_AUTOCLOSE));
await win.closed;
