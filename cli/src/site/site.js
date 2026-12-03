'use strict';

const MILLISECONDS_PER_HOUR = 3600000;
const MILLISECONDS_PER_MINUTE = 60000;
const ROWS_SHOWN_BEFORE_SHOW_ALL = 15;
const SUBCOMMANDS_NAMED_UNDER_A_PROGRAM = 5;
const SESSIONS_SHOWN_BEFORE_SHOW_ALL = 100;
const CARD_SIDE_PADDING = 24;
const NARROWEST_CHART = 320;
const COLUMN_MAX_WIDTH = 24;
const SURFACE_GAP = 2;
const COLUMN_CORNER_RADIUS = 4;
const AXIS_LABEL_MIN_SPACING = 64;
const FIRST_REQUEST_OF_DAY_LABEL_MIN_SPACING = 44;
const CHART_HEIGHT = 240;
const PLOT_MARGIN = { left: 52, right: 12, top: 8, bottom: 26 };
const TOOLTIP_OFFSET = 14;
const MCP_TOOL_NAME = /^mcp__(.+?)__(.+)$/;
const SESSION_ROUTE = /^#\/session\/([0-9a-f-]+)$/i;

const wholeNumberFormat = new Intl.NumberFormat('en-US');
const compactNumberFormat = new Intl.NumberFormat('en-US', { notation: 'compact', maximumSignificantDigits: 3 });
const dollarFormat = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD', maximumFractionDigits: 0 });
const percentFormat = new Intl.NumberFormat('en-US', { style: 'percent', maximumFractionDigits: 1 });
const dayFormat = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric' });
const weekdayAndDayFormat = new Intl.DateTimeFormat('en-US', { weekday: 'short', month: 'short', day: 'numeric' });
const momentFormat = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });

const pageElement = document.getElementById('page');
const tooltipElement = document.getElementById('tooltip');
const readNewLinesButton = document.getElementById('read-new-lines');
const readStatusElement = document.getElementById('read-status');

const SESSION_COLUMNS = [
  { key: 'title', label: 'Session', isNumber: false },
  { key: 'project', label: 'Project', isNumber: false },
  { key: 'last_record_ms', label: 'Last active', isNumber: true },
  { key: 'requests', label: 'Requests', isNumber: true },
  { key: 'subagents', label: 'Subagents', isNumber: true },
  { key: 'tokens', label: 'Tokens through the model', isNumber: true },
  { key: 'harness_cost_usd', label: 'Cost at API prices', isNumber: true },
];

const overviewView = {
  overview: null,
  sortKey: 'tokens',
  isDescending: true,
  filterText: '',
  showsEverySession: false,
  agentColourBy: 'job',
  hiddenAgentSessions: new Set(),
};
const sessionView = { account: null, everyRowShownFor: new Set() };

const PIECE_KINDS = new Map([
  ['start of context', { name: 'System prompt and tool definitions', detail: 'what every context starts with, before any work' }],
  ['tool result', { name: 'Tool results', detail: 'what tools returned' }],
  ['attachment', { name: 'Harness attachments', detail: 'skill lists, instructions, MCP notes and reminders the harness adds' }],
  ['model thinking', { name: 'Model thinking', detail: 'written once, then read again like everything else' }],
  ['tool input', { name: 'Tool calls the model wrote', detail: 'commands, edits and other tool inputs' }],
  ['compaction summary', { name: 'Compaction summaries', detail: 'what a compaction leaves in place of the old context' }],
  ['prompt', { name: 'Messages to the agent', detail: 'yours, notices from the harness, and briefs to subagents' }],
  ['model text', { name: 'Model replies', detail: 'the text the model wrote to you' }],
  ['not recorded', { name: 'Not recorded', detail: 'context growth the transcript shows no content for' }],
]);
let contextChartOnPage = null;

function escapeHtml(text) {
  return String(text)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function formatWholeNumber(number) {
  return wholeNumberFormat.format(number ?? 0);
}

function formatCompactNumber(number) {
  return compactNumberFormat.format(number ?? 0);
}

function formatDollars(dollars) {
  return dollars == null ? 'not recorded' : dollarFormat.format(dollars);
}

function formatShare(part, whole) {
  return whole > 0 ? percentFormat.format(part / whole) : percentFormat.format(0);
}

function formatDuration(milliseconds) {
  if (milliseconds == null) {
    return 'not recorded';
  }
  if (milliseconds >= MILLISECONDS_PER_HOUR) {
    return `${(milliseconds / MILLISECONDS_PER_HOUR).toFixed(1)} h`;
  }
  if (milliseconds >= MILLISECONDS_PER_MINUTE) {
    return `${Math.round(milliseconds / MILLISECONDS_PER_MINUTE)} min`;
  }
  return `${(milliseconds / 1000).toFixed(1)} s`;
}

function formatBytes(bytes) {
  if (bytes >= 1048576) {
    return `${(bytes / 1048576).toFixed(1)} MB`;
  }
  if (bytes >= 1024) {
    return `${Math.round(bytes / 1024)} KB`;
  }
  return `${bytes} B`;
}

function formatMoment(unixMilliseconds) {
  return unixMilliseconds == null ? 'not recorded' : momentFormat.format(new Date(unixMilliseconds));
}

function formatDay(unixMilliseconds) {
  return dayFormat.format(new Date(unixMilliseconds));
}

function formatWeekdayAndDay(unixMilliseconds) {
  return weekdayAndDayFormat.format(new Date(unixMilliseconds));
}

function pixels(length) {
  return Math.round(length * 10) / 10;
}

function tokensThroughTheModel(spend) {
  return spend.input_tokens + spend.output_tokens + spend.cache_write_tokens + spend.cache_read_tokens;
}

function sessionTitle(session) {
  return session.custom_title || session.generated_title || session.title || 'Untitled session';
}

function projectName(session) {
  const workingDirectory = session.working_directory;
  if (workingDirectory) {
    return workingDirectory.split('/').filter(Boolean).pop() || workingDirectory;
  }
  return session.project_folder;
}

function chartWidthOnPage() {
  const pageWidth = pageElement.clientWidth || 1168;
  return Math.max(NARROWEST_CHART, pageWidth - 2 * CARD_SIDE_PADDING - 2 * CARD_SIDE_PADDING);
}

function statTiles(tiles) {
  const tileMarkup = tiles
    .map(
      (tile) => `<div class="stat-tile">
        <div class="stat-label">${escapeHtml(tile.label)}</div>
        <div class="stat-value">${escapeHtml(tile.value)}</div>
        ${tile.note ? `<div class="stat-note">${escapeHtml(tile.note)}</div>` : ''}
      </div>`,
    )
    .join('');
  return `<div class="stat-tiles">${tileMarkup}</div>`;
}

function card(title, detail, body) {
  return `<section class="card">
    <h2 class="card-title">${escapeHtml(title)}</h2>
    <p class="card-detail">${escapeHtml(detail)}</p>
    ${body}
  </section>`;
}

function axisTicks(largestValue) {
  if (largestValue <= 0) {
    return [0, 1];
  }
  const roughStep = largestValue / 4;
  const magnitude = 10 ** Math.floor(Math.log10(roughStep));
  const step = [1, 2, 5, 10].map((multiple) => multiple * magnitude).find((candidate) => candidate >= roughStep);
  const ticks = [0];
  while (ticks[ticks.length - 1] < largestValue) {
    ticks.push(ticks.length * step);
  }
  return ticks;
}

function plotArea(chartWidth) {
  return {
    left: PLOT_MARGIN.left,
    top: PLOT_MARGIN.top,
    width: chartWidth - PLOT_MARGIN.left - PLOT_MARGIN.right,
    height: CHART_HEIGHT - PLOT_MARGIN.top - PLOT_MARGIN.bottom,
    baseline: CHART_HEIGHT - PLOT_MARGIN.bottom,
  };
}

function valueAxis(plot, ticks) {
  const largestTick = ticks[ticks.length - 1];
  return ticks
    .map((tick) => {
      const y = pixels(plot.baseline - (tick / largestTick) * plot.height);
      const lineClass = tick === 0 ? 'baseline' : 'gridline';
      return `<line class="${lineClass}" x1="${plot.left}" x2="${plot.left + plot.width}" y1="${y}" y2="${y}"></line>
        <text x="${plot.left - 8}" y="${y + 4}" text-anchor="end">${escapeHtml(formatCompactNumber(tick))}</text>`;
    })
    .join('');
}

function sumsByLocalDay(hourRows, summedFields) {
  const emptyDay = (dayStart) => Object.fromEntries([['dayStart', dayStart], ...summedFields.map((field) => [field, 0])]);
  const dayByStart = new Map();
  for (const hour of hourRows) {
    const hourStart = new Date(hour.hours_since_1970 * MILLISECONDS_PER_HOUR);
    const dayStart = new Date(hourStart.getFullYear(), hourStart.getMonth(), hourStart.getDate()).getTime();
    const day = dayByStart.get(dayStart) ?? emptyDay(dayStart);
    for (const field of summedFields) {
      day[field] += hour[field];
    }
    dayByStart.set(dayStart, day);
  }
  if (dayByStart.size === 0) {
    return [];
  }
  const dayStarts = [...dayByStart.keys()];
  const lastDayStart = Math.max(...dayStarts);
  const days = [];
  for (let cursor = new Date(Math.min(...dayStarts)); cursor.getTime() <= lastDayStart; cursor.setDate(cursor.getDate() + 1)) {
    days.push(dayByStart.get(cursor.getTime()) ?? emptyDay(cursor.getTime()));
  }
  return days;
}

function tokensByLocalDay(hours) {
  return sumsByLocalDay(hours, ['main_thread_tokens', 'subagent_tokens', 'main_thread_requests', 'subagent_requests']);
}

function columnShape(x, y, width, height, cornerRadius) {
  const radius = Math.max(0, Math.min(cornerRadius, height, width / 2));
  const right = x + width;
  const bottom = y + height;
  return `M${pixels(x)},${pixels(bottom)}V${pixels(y + radius)}Q${pixels(x)},${pixels(y)} ${pixels(x + radius)},${pixels(y)}H${pixels(right - radius)}Q${pixels(right)},${pixels(y)} ${pixels(right)},${pixels(y + radius)}V${pixels(bottom)}Z`;
}

function seriesLegend() {
  return `<ul class="legend">
    <li><span class="swatch main-thread"></span>Main thread</li>
    <li><span class="swatch subagents"></span>Subagents</li>
  </ul>`;
}

function dayColumnsChart(days, chartWidth, { valueOf, tipLinesOf, columns, ariaLabel }) {
  const plot = plotArea(chartWidth);
  const ticks = axisTicks(Math.max(...days.map(valueOf)));
  const largestTick = ticks[ticks.length - 1];
  const bandWidth = plot.width / days.length;
  const columnWidth = Math.max(1, Math.min(COLUMN_MAX_WIDTH, bandWidth - SURFACE_GAP));
  const bands = days.map((day, dayPosition) => ({
    day,
    bandLeft: plot.left + dayPosition * bandWidth,
    bandWidth,
    columnLeft: plot.left + dayPosition * bandWidth + (bandWidth - columnWidth) / 2,
    columnWidth,
  }));
  let lastLabelCenter = -Infinity;
  const columnShapes = bands
    .map(({ day, bandLeft, bandWidth, columnLeft, columnWidth }) => {
      const height = (valueOf(day) / largestTick) * plot.height;
      const column =
        height > 0
          ? `<path class="column subagents" d="${columnShape(columnLeft, plot.baseline - height, columnWidth, height, COLUMN_CORNER_RADIUS)}"></path>`
          : '';
      const bandCenter = bandLeft + bandWidth / 2;
      const labelFits = bandCenter - lastLabelCenter >= AXIS_LABEL_MIN_SPACING;
      if (labelFits) {
        lastLabelCenter = bandCenter;
      }
      const dayLabel = labelFits
        ? `<text x="${pixels(bandCenter)}" y="${plot.baseline + 17}" text-anchor="middle">${escapeHtml(formatDay(day.dayStart))}</text>`
        : '';
      const tip = [formatWeekdayAndDay(day.dayStart), ...tipLinesOf(day)].join('\n');
      return `${column}${dayLabel}
        <rect class="hit" x="${pixels(bandLeft)}" y="${plot.top}" width="${pixels(bandWidth)}" height="${plot.height}" data-tip="${escapeHtml(tip)}"></rect>`;
    })
    .join('');
  const tableRows = days
    .map(
      (day) => `<tr>
        <td>${escapeHtml(formatDay(day.dayStart))}</td>
        ${columns.map((column) => `<td class="number">${escapeHtml(column.cellOf(day))}</td>`).join('')}
      </tr>`,
    )
    .join('');
  return `<svg class="chart" width="${chartWidth}" height="${CHART_HEIGHT}" viewBox="0 0 ${chartWidth} ${CHART_HEIGHT}" role="img" aria-label="${escapeHtml(ariaLabel)}">
      ${valueAxis(plot, ticks)}${columnShapes}
    </svg>
    <details class="table-view">
      <summary>Show as a table</summary>
      <div class="table-scroll"><table>
        <thead><tr><th>Day</th>${columns.map((column) => `<th class="number">${escapeHtml(column.title)}</th>`).join('')}</tr></thead>
        <tbody>${tableRows}</tbody>
      </table></div>
    </details>`;
}

function agentTokensPerDayChart(agentTokensByHour, chartWidth) {
  const days = sumsByLocalDay(agentTokensByHour, ['tokens', 'requests']);
  if (days.length === 0) {
    return '<p class="page-note">No agents in the store yet.</p>';
  }
  return dayColumnsChart(days, chartWidth, {
    valueOf: (day) => day.tokens,
    tipLinesOf: (day) => [`${formatCompactNumber(day.tokens)} tokens in ${formatWholeNumber(day.requests)} requests`],
    columns: [
      { title: 'Tokens', cellOf: (day) => formatCompactNumber(day.tokens) },
      { title: 'Requests', cellOf: (day) => formatWholeNumber(day.requests) },
    ],
    ariaLabel: 'Tokens spent by all agents per day',
  });
}

const AGENT_JOBS = [
  { job: 'reads', name: 'Reading' },
  { job: 'reviews', name: 'Reviewing' },
  { job: 'writes', name: 'Writing' },
  { job: 'other', name: 'Other' },
];
const AGENT_DOT_RADIUS = 2.5;
const SESSIONS_COLOURED_BY_NAME = 8;
const SESSION_COLOUR_PAIRS_TOLD_APART = new Set([
  '1,2', '1,3', '1,4', '1,5', '1,6', '1,7', '1,8', '2,3', '2,4', '2,5', '2,6', '2,7', '3,4',
  '3,8', '4,5', '4,8', '5,6', '5,8', '6,7', '6,8', '7,8',
]);
const SESSION_AREA_PADDING = AGENT_DOT_RADIUS + 3;
const SHARE_OF_A_DAY_THE_DOTS_SPREAD_OVER = 0.7;
const SHARE_OF_A_DAY_THE_MEDIAN_SPANS = 0.9;
const GOLDEN_RATIO_FRACTION = 0.6180339887;

function median(sortedValues) {
  const middle = Math.floor(sortedValues.length / 2);
  return sortedValues.length % 2 === 1 ? sortedValues[middle] : (sortedValues[middle - 1] + sortedValues[middle]) / 2;
}

function localDayStart(unixMilliseconds) {
  const moment = new Date(unixMilliseconds);
  return new Date(moment.getFullYear(), moment.getMonth(), moment.getDate()).getTime();
}

function agentsByLocalDay(agents) {
  const agentsByDayStart = new Map();
  for (const agent of agents) {
    const dayStart = localDayStart(agent.started_ms);
    agentsByDayStart.set(dayStart, [...(agentsByDayStart.get(dayStart) ?? []), agent]);
  }
  const dayStarts = [...agentsByDayStart.keys()];
  const lastDayStart = Math.max(...dayStarts);
  const days = [];
  for (let cursor = new Date(Math.min(...dayStarts)); cursor.getTime() <= lastDayStart; cursor.setDate(cursor.getDate() + 1)) {
    const agentsOfTheDay = (agentsByDayStart.get(cursor.getTime()) ?? []).slice().sort((left, right) => left.tokens - right.tokens);
    days.push({
      dayStart: cursor.getTime(),
      agents: agentsOfTheDay,
      medianTokens: agentsOfTheDay.length > 0 ? median(agentsOfTheDay.map((agent) => agent.tokens)) : 0,
    });
  }
  return days;
}

function powersOfTenSpanning(smallest, largest) {
  const powers = [];
  for (let exponent = Math.floor(Math.log10(smallest)); exponent <= Math.ceil(Math.log10(largest)); exponent += 1) {
    powers.push(10 ** exponent);
  }
  return powers;
}

function sessionsThatSpentTheMostThroughAgents(agents, sessions) {
  const titleOfSession = new Map(sessions.map((session) => [session.session_id, session.title]));
  const agentsBySession = new Map();
  for (const agent of agents) {
    agentsBySession.set(agent.session_id, [...(agentsBySession.get(agent.session_id) ?? []), agent]);
  }
  const ranked = [...agentsBySession.entries()]
    .map(([sessionId, agentsOfTheSession]) => ({
      sessionId,
      title: titleOfSession.get(sessionId) || `Untitled session ${sessionId.slice(0, 8)}`,
      agents: agentsOfTheSession.length,
      tokens: agentsOfTheSession.reduce((sum, agent) => sum + agent.tokens, 0),
      firstDayStart: localDayStart(Math.min(...agentsOfTheSession.map((agent) => agent.started_ms))),
      lastDayStart: localDayStart(Math.max(...agentsOfTheSession.map((agent) => agent.started_ms))),
    }))
    .sort((left, right) => right.tokens - left.tokens)
    .slice(0, SESSIONS_COLOURED_BY_NAME);
  const coloured = [];
  for (const session of ranked) {
    const runsAlongside = coloured.filter((other) => other.firstDayStart <= session.lastDayStart && session.firstDayStart <= other.lastDayStart);
    const unusedSlots = Array.from({ length: SESSIONS_COLOURED_BY_NAME }, (_, slotPosition) => slotPosition + 1).filter(
      (slot) => !coloured.some((other) => other.slot === slot),
    );
    const toldApartFromEveryOneAlongside = (slot) =>
      runsAlongside.every((other) => SESSION_COLOUR_PAIRS_TOLD_APART.has([slot, other.slot].sort((left, right) => left - right).join(',')));
    coloured.push({ ...session, slot: unusedSlots.find(toldApartFromEveryOneAlongside) ?? unusedSlots[0] });
  }
  return coloured;
}

function agentColourControls(view, colouredSessions) {
  const segment = (colourBy, name) =>
    `<button type="button" data-agent-colour-by="${colourBy}" aria-pressed="${view.agentColourBy === colourBy}">${name}</button>`;
  const sessionButtons =
    view.agentColourBy === 'session'
      ? `<button type="button" class="quiet-button" data-show-agent-sessions="all">Show all</button>
         <button type="button" class="quiet-button" data-show-agent-sessions="none">Show none</button>`
      : '';
  return `<div class="chart-controls">
      <span class="control-label">Colour by</span>
      <span class="segmented">${segment('job', 'Job')}${segment('session', 'Session')}</span>
      ${sessionButtons}
    </div>
    ${
      view.agentColourBy === 'session'
        ? `<ul class="session-legend">${colouredSessions
            .map(
              (session) => `<li><button type="button" class="session-toggle" data-toggle-agent-session="${escapeHtml(session.sessionId)}" aria-pressed="${!view.hiddenAgentSessions.has(session.sessionId)}">
                <span class="swatch session-slot-${session.slot}"></span>${escapeHtml(session.title)}
                <span class="session-tokens">${escapeHtml(formatCompactNumber(session.tokens))}</span>
              </button></li>`,
            )
            .join('')}</ul>`
        : agentJobLegend()
    }`;
}

function agentJobLegend() {
  return `<ul class="legend">${AGENT_JOBS.map(({ job, name }) => `<li><span class="swatch job-${job}"></span>${name}</li>`).join('')}</ul>`;
}

function tokensPerAgentChart(agents, sessions, view, chartWidth) {
  if (agents.length === 0) {
    return '<p class="page-note">No agents in the store yet.</p>';
  }
  const days = agentsByLocalDay(agents);
  const plot = plotArea(chartWidth);
  const colouredSessions = sessionsThatSpentTheMostThroughAgents(agents, sessions);
  const shownSessionById = new Map(
    view.agentColourBy === 'session'
      ? colouredSessions.filter((session) => !view.hiddenAgentSessions.has(session.sessionId)).map((session) => [session.sessionId, session])
      : [],
  );
  const dotClassOf = (agent) => {
    if (view.agentColourBy === 'job') {
      return `job-${agent.job}`;
    }
    const shownSession = shownSessionById.get(agent.session_id);
    return shownSession ? `session-slot-${shownSession.slot}` : 'outside-the-shown-sessions';
  };
  const ticks = powersOfTenSpanning(Math.max(1, Math.min(...agents.map((agent) => agent.tokens))), Math.max(...agents.map((agent) => agent.tokens)));
  const logOfLowestTick = Math.log10(ticks[0]);
  const logSpan = Math.log10(ticks[ticks.length - 1]) - logOfLowestTick;
  const heightOf = (tokens) => plot.baseline - ((Math.log10(Math.max(tokens, ticks[0])) - logOfLowestTick) / logSpan) * plot.height;
  const axis = ticks
    .map((tick, tickPosition) => {
      const y = pixels(heightOf(tick));
      return `<line class="${tickPosition === 0 ? 'baseline' : 'gridline'}" x1="${plot.left}" x2="${plot.left + plot.width}" y1="${y}" y2="${y}"></line>
        <text x="${plot.left - 8}" y="${y + 4}" text-anchor="end">${escapeHtml(formatCompactNumber(tick))}</text>`;
    })
    .join('');
  const bandWidth = plot.width / days.length;
  const jobName = new Map(AGENT_JOBS.map(({ job, name }) => [job, name]));
  let lastLabelCenter = -Infinity;
  const dayMarks = days
    .map((day, dayPosition) => {
      const bandLeft = plot.left + dayPosition * bandWidth;
      const bandCenter = bandLeft + bandWidth / 2;
      const labelFits = bandCenter - lastLabelCenter >= AXIS_LABEL_MIN_SPACING;
      if (labelFits) {
        lastLabelCenter = bandCenter;
      }
      const dayLabel = labelFits
        ? `<text x="${pixels(bandCenter)}" y="${plot.baseline + 17}" text-anchor="middle">${escapeHtml(formatDay(day.dayStart))}</text>`
        : '';
      const dayTip = [
        formatWeekdayAndDay(day.dayStart),
        day.agents.length > 0
          ? `${formatWholeNumber(day.agents.length)} agents, the middle one spent ${formatCompactNumber(day.medianTokens)} tokens`
          : 'No agents',
      ].join('\n');
      const dayHit = `<rect class="hit" x="${pixels(bandLeft)}" y="${plot.top}" width="${pixels(bandWidth)}" height="${plot.height}" data-tip="${escapeHtml(dayTip)}"></rect>`;
      const dots = day.agents
        .map((agent, agentPosition) => {
          const spread = ((agentPosition * GOLDEN_RATIO_FRACTION) % 1) - 0.5;
          const x = bandCenter + spread * bandWidth * SHARE_OF_A_DAY_THE_DOTS_SPREAD_OVER;
          const tip = [
            agent.description || 'Untitled agent',
            `${jobName.get(agent.job)}, ${formatCompactNumber(agent.tokens)} tokens`,
            formatMoment(agent.started_ms),
          ].join('\n');
          return `<circle class="dot ${dotClassOf(agent)}" cx="${pixels(x)}" cy="${pixels(heightOf(agent.tokens))}" r="${AGENT_DOT_RADIUS}" data-tip="${escapeHtml(tip)}"></circle>`;
        })
        .join('');
      const medianHalfWidth = (bandWidth * SHARE_OF_A_DAY_THE_MEDIAN_SPANS) / 2;
      const medianMark =
        day.agents.length > 0
          ? `<line class="median" x1="${pixels(bandCenter - medianHalfWidth)}" x2="${pixels(bandCenter + medianHalfWidth)}" y1="${pixels(heightOf(day.medianTokens))}" y2="${pixels(heightOf(day.medianTokens))}"></line>`
          : '';
      const sessionAreas = [...shownSessionById.values()]
        .map((session) => {
          const agentsOfTheSession = day.agents.filter((agent) => agent.session_id === session.sessionId);
          if (agentsOfTheSession.length === 0) {
            return '';
          }
          const top = heightOf(Math.max(...agentsOfTheSession.map((agent) => agent.tokens))) - SESSION_AREA_PADDING;
          const bottom = heightOf(Math.min(...agentsOfTheSession.map((agent) => agent.tokens))) + SESSION_AREA_PADDING;
          const areaTip = [
            session.title,
            `${formatWholeNumber(agentsOfTheSession.length)} of its agents started ${formatWeekdayAndDay(day.dayStart)}`,
            `${formatWholeNumber(session.agents)} agents and ${formatCompactNumber(session.tokens)} tokens in all`,
          ].join('\n');
          return `<rect class="session-area session-slot-${session.slot}" x="${pixels(bandLeft)}" y="${pixels(top)}" width="${pixels(bandWidth)}" height="${pixels(bottom - top)}" data-tip="${escapeHtml(areaTip)}"></rect>`;
        })
        .join('');
      return { under: `${dayHit}${dayLabel}${sessionAreas}`, over: `${dots}${medianMark}` };
    });
  const tableRows = days
    .map(
      (day) => `<tr>
        <td>${escapeHtml(formatDay(day.dayStart))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(day.agents.length))}</td>
        <td class="number">${day.agents.length > 0 ? escapeHtml(formatCompactNumber(day.medianTokens)) : ''}</td>
      </tr>`,
    )
    .join('');
  return `${agentColourControls(view, colouredSessions)}
    <svg class="chart" width="${chartWidth}" height="${CHART_HEIGHT}" viewBox="0 0 ${chartWidth} ${CHART_HEIGHT}" role="img" aria-label="Tokens each agent spent, one dot per agent, by the day it started">
      ${axis}${dayMarks.map((marks) => marks.under).join('')}${dayMarks.map((marks) => marks.over).join('')}
    </svg>
    <details class="table-view">
      <summary>Show as a table</summary>
      <div class="table-scroll"><table>
        <thead><tr><th>Day</th><th class="number">Agents</th><th class="number">Middle agent's tokens</th></tr></thead>
        <tbody>${tableRows}</tbody>
      </table></div>
    </details>`;
}

function tokensPerDayChart(hours, chartWidth) {
  const days = tokensByLocalDay(hours);
  if (days.length === 0) {
    return '<p class="page-note">No requests in the store for this yet.</p>';
  }
  const plot = plotArea(chartWidth);
  const ticks = axisTicks(Math.max(...days.map((day) => day.main_thread_tokens + day.subagent_tokens)));
  const largestTick = ticks[ticks.length - 1];
  const bandWidth = plot.width / days.length;
  const columnWidth = Math.max(1, Math.min(COLUMN_MAX_WIDTH, bandWidth - SURFACE_GAP));
  const labelEvery = Math.max(1, Math.ceil(days.length / Math.max(1, Math.floor(plot.width / AXIS_LABEL_MIN_SPACING))));
  const columns = days
    .map((day, dayPosition) => {
      const bandLeft = plot.left + dayPosition * bandWidth;
      const columnLeft = bandLeft + (bandWidth - columnWidth) / 2;
      const mainThreadHeight = (day.main_thread_tokens / largestTick) * plot.height;
      const subagentHeight = (day.subagent_tokens / largestTick) * plot.height;
      const gapBetweenSegments = mainThreadHeight > 0 && subagentHeight > SURFACE_GAP ? SURFACE_GAP : 0;
      const mainThreadTop = plot.baseline - mainThreadHeight;
      const mainThreadCorner = subagentHeight > 0 ? 0 : COLUMN_CORNER_RADIUS;
      const mainThreadColumn =
        mainThreadHeight > 0
          ? `<path class="column main-thread" d="${columnShape(columnLeft, mainThreadTop, columnWidth, mainThreadHeight, mainThreadCorner)}"></path>`
          : '';
      const subagentColumn =
        subagentHeight > 0
          ? `<path class="column subagents" d="${columnShape(columnLeft, mainThreadTop - subagentHeight, columnWidth, subagentHeight - gapBetweenSegments, COLUMN_CORNER_RADIUS)}"></path>`
          : '';
      const dayLabel =
        dayPosition % labelEvery === 0
          ? `<text x="${pixels(bandLeft + bandWidth / 2)}" y="${plot.baseline + 17}" text-anchor="middle">${escapeHtml(formatDay(day.dayStart))}</text>`
          : '';
      const tip = [
        formatWeekdayAndDay(day.dayStart),
        `Main thread ${formatCompactNumber(day.main_thread_tokens)} tokens in ${formatWholeNumber(day.main_thread_requests)} requests`,
        `Subagents ${formatCompactNumber(day.subagent_tokens)} tokens in ${formatWholeNumber(day.subagent_requests)} requests`,
      ].join('\n');
      return `${mainThreadColumn}${subagentColumn}${dayLabel}
        <rect class="hit" x="${pixels(bandLeft)}" y="${plot.top}" width="${pixels(bandWidth)}" height="${plot.height}" data-tip="${escapeHtml(tip)}"></rect>`;
    })
    .join('');
  const tableRows = days
    .map(
      (day) => `<tr>
        <td>${escapeHtml(formatDay(day.dayStart))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(day.main_thread_tokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(day.subagent_tokens))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(day.main_thread_requests + day.subagent_requests))}</td>
      </tr>`,
    )
    .join('');
  return `${seriesLegend()}
    <svg class="chart" width="${chartWidth}" height="${CHART_HEIGHT}" viewBox="0 0 ${chartWidth} ${CHART_HEIGHT}" role="img" aria-label="Tokens through the model per day, main thread and subagents">
      ${valueAxis(plot, ticks)}${columns}
    </svg>
    <details class="table-view">
      <summary>Show as a table</summary>
      <div class="table-scroll"><table>
        <thead><tr><th>Day</th><th class="number">Main thread tokens</th><th class="number">Subagent tokens</th><th class="number">Requests</th></tr></thead>
        <tbody>${tableRows}</tbody>
      </table></div>
    </details>`;
}

function contextChart(requests, chartWidth) {
  const requestCount = requests.first_entry_ms.length;
  if (requestCount === 0) {
    contextChartOnPage = null;
    return '<p class="page-note">The main thread made no requests.</p>';
  }
  const plot = plotArea(chartWidth);
  const ticks = axisTicks(Math.max(...requests.context_tokens));
  const largestTick = ticks[ticks.length - 1];
  const lastRequestPosition = Math.max(1, requestCount - 1);
  const xOfRequest = (requestPosition) => plot.left + (requestPosition / lastRequestPosition) * plot.width;
  const yOfContext = (contextTokens) => plot.baseline - (contextTokens / largestTick) * plot.height;
  const linePoints = requests.context_tokens
    .map((contextTokens, requestPosition) => `${pixels(xOfRequest(requestPosition))},${pixels(yOfContext(contextTokens))}`)
    .join(' ');
  const dayLabels = [];
  let lastLabelledDay = null;
  let lastLabelX = -Infinity;
  requests.first_entry_ms.forEach((firstEntryMs, requestPosition) => {
    const day = formatDay(firstEntryMs);
    const x = xOfRequest(requestPosition);
    if (day !== lastLabelledDay && x - lastLabelX >= FIRST_REQUEST_OF_DAY_LABEL_MIN_SPACING) {
      dayLabels.push(`<text x="${pixels(x)}" y="${plot.baseline + 17}">${escapeHtml(day)}</text>`);
      lastLabelX = x;
    }
    lastLabelledDay = day;
  });
  contextChartOnPage = { requests, plot, largestTick, lastRequestPosition, chartWidth };
  return `<svg class="chart" width="${chartWidth}" height="${CHART_HEIGHT}" viewBox="0 0 ${chartWidth} ${CHART_HEIGHT}" role="img" aria-label="Context size of the main thread at each request">
      ${valueAxis(plot, ticks)}
      <polygon class="context-area" points="${plot.left},${plot.baseline} ${linePoints} ${plot.left + plot.width},${plot.baseline}"></polygon>
      <polyline class="context-line" points="${linePoints}"></polyline>
      ${dayLabels.join('')}
      <line id="context-crosshair" class="crosshair" y1="${plot.top}" y2="${plot.baseline}" visibility="hidden"></line>
      <circle id="context-marker" class="marker" r="4" visibility="hidden"></circle>
      <rect class="hit-area" id="context-hit-area" x="${plot.left}" y="${plot.top}" width="${plot.width}" height="${plot.height}" fill="transparent"></rect>
    </svg>`;
}

function meter(seriesClass, part, whole) {
  const filledShare = whole > 0 ? Math.min(100, (part / whole) * 100) : 0;
  return `<div class="meter"><div class="meter-fill ${seriesClass}" style="width:${pixels(filledShare)}%"></div></div>`;
}

function showAllButton(showAllKey, rowCount, noun) {
  return `<button class="quiet-button show-all" type="button" data-show-all="${showAllKey}">Show all ${escapeHtml(formatWholeNumber(rowCount))} ${escapeHtml(noun)}</button>`;
}

function agentName(agent) {
  if (agent.is_main_thread) {
    return { name: 'Main thread', detail: 'the session you talked to' };
  }
  const settings = [agent.agent_type, agent.requested_model, agent.effort].filter(Boolean).join(', ');
  return { name: agent.description || agent.agent_type || 'Subagent', detail: settings || 'no settings recorded' };
}

function costAtListPrices(agent) {
  if (agent.requests === 0) {
    return 'no requests';
  }
  if (agent.requests_on_a_model_with_no_list_price > 0) {
    return 'no list price for its model';
  }
  return dollarFormat.format(agent.list_price_usd_of_the_priced_requests);
}

function launchedAgentsTable(launchedAgents) {
  const largestAgentTokens = Math.max(1, ...launchedAgents.map(tokensThroughTheModel));
  const agentRows = launchedAgents
    .map((agent) => {
      const agentTokens = tokensThroughTheModel(agent);
      const settings = [agent.kind, agent.launches > 1 ? `${formatWholeNumber(agent.launches)} messages` : null].filter(Boolean).join(', ');
      return `<tr class="link-row" data-session="${escapeHtml(agent.launched_session_id)}">
        <td><div class="name-cell"><span class="swatch subagents"></span><div>
          <div class="row-name">${escapeHtml(agent.description || agent.kind || 'Agent')}</div><div class="row-detail">${escapeHtml(settings || 'no kind recorded')}</div>
        </div></div></td>
        <td class="number">${escapeHtml(formatWholeNumber(agent.requests))}</td>
        <td class="meter-cell">${meter('subagents', agentTokens, largestAgentTokens)}</td>
        <td class="number">${escapeHtml(formatCompactNumber(agentTokens))}</td>
        <td class="number">${escapeHtml(costAtListPrices(agent))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(agent.largest_context_tokens))}</td>
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>
        <th>Agent</th><th class="number">Requests</th><th colspan="2">Tokens through the model</th>
        <th class="number">Cost at list prices</th><th class="number">Largest context</th>
      </tr></thead>
      <tbody>${agentRows}</tbody>
    </table></div>`;
}

function whoSpentIt(agents, showsEveryAgent) {
  const mainThread = agents.find((agent) => agent.is_main_thread);
  const subagents = agents.filter((agent) => !agent.is_main_thread);
  const mainThreadTokens = mainThread ? tokensThroughTheModel(mainThread) : 0;
  const subagentTokens = subagents.reduce((sum, agent) => sum + tokensThroughTheModel(agent), 0);
  const sessionTokens = mainThreadTokens + subagentTokens;
  const largestAgentTokens = Math.max(1, ...agents.map(tokensThroughTheModel));
  const shownAgents = showsEveryAgent ? agents : agents.slice(0, ROWS_SHOWN_BEFORE_SHOW_ALL);
  const agentRows = shownAgents
    .map((agent) => {
      const { name, detail } = agentName(agent);
      const seriesClass = agent.is_main_thread ? 'main-thread' : 'subagents';
      const agentTokens = tokensThroughTheModel(agent);
      return `<tr>
        <td><div class="name-cell"><span class="swatch ${seriesClass}"></span><div>
          <div class="row-name">${escapeHtml(name)}</div><div class="row-detail">${escapeHtml(detail)}</div>
        </div></div></td>
        <td class="number">${escapeHtml(formatWholeNumber(agent.requests))}</td>
        <td class="meter-cell">${meter(seriesClass, agentTokens, largestAgentTokens)}</td>
        <td class="number">${escapeHtml(formatCompactNumber(agentTokens))}</td>
        <td class="number">${escapeHtml(costAtListPrices(agent))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(agent.output_tokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(agent.largest_context_tokens))}</td>
        <td class="number">${escapeHtml(formatDuration(agent.model_ms))}</td>
      </tr>`;
    })
    .join('');
  const splitBar =
    sessionTokens > 0
      ? `<div class="split-bar">
          <div class="split-part main-thread" style="flex:${mainThreadTokens}"></div>
          <div class="split-part subagents" style="flex:${subagentTokens}"></div>
        </div>`
      : '';
  return `${splitBar}
    <ul class="legend">
      <li><span class="swatch main-thread"></span>Main thread <strong>${escapeHtml(formatCompactNumber(mainThreadTokens))}</strong> ${escapeHtml(formatShare(mainThreadTokens, sessionTokens))}</li>
      <li><span class="swatch subagents"></span>${escapeHtml(formatWholeNumber(subagents.length))} subagents <strong>${escapeHtml(formatCompactNumber(subagentTokens))}</strong> ${escapeHtml(formatShare(subagentTokens, sessionTokens))}</li>
    </ul>
    <div class="table-scroll"><table>
      <thead><tr>
        <th>Agent</th><th class="number">Requests</th><th colspan="2">Tokens through the model</th>
        <th class="number">Cost at list prices</th><th class="number">Output tokens</th><th class="number">Largest context</th><th class="number">Model time</th>
      </tr></thead>
      <tbody>${agentRows}</tbody>
    </table></div>
    ${agents.length > shownAgents.length ? showAllButton('agents', agents.length, 'agents') : ''}`;
}

function toolName(tool) {
  const mcpName = MCP_TOOL_NAME.exec(tool.tool_name);
  const name = mcpName ? mcpName[2] : tool.tool_name;
  const details = [];
  if (mcpName) {
    details.push(`from ${mcpName[1]}`);
  }
  if (tool.waits_on_the_person) {
    details.push('waits on your answer');
  }
  if (tool.main_thread_calls < tool.calls) {
    details.push(`${formatWholeNumber(tool.calls - tool.main_thread_calls)} by subagents`);
  }
  return { name, detail: details.join(', ') };
}

function toolsTable(tools, showsEveryTool) {
  if (tools.length === 0) {
    return '<p class="page-note">No tool calls in this session.</p>';
  }
  const mostCalls = Math.max(1, ...tools.map((tool) => tool.calls));
  const shownTools = showsEveryTool ? tools : tools.slice(0, ROWS_SHOWN_BEFORE_SHOW_ALL);
  const toolRows = shownTools
    .map((tool) => {
      const { name, detail } = toolName(tool);
      const answeredCalls = tool.calls - tool.calls_without_a_result;
      return `<tr>
        <td><div class="row-name">${escapeHtml(name)}</div>${detail ? `<div class="row-detail">${escapeHtml(detail)}</div>` : ''}</td>
        <td class="meter-cell">${meter('neutral', tool.calls, mostCalls)}</td>
        <td class="number">${escapeHtml(formatWholeNumber(tool.calls))}</td>
        <td class="number">${escapeHtml(formatDuration(tool.waited_ms))}</td>
        <td class="number">${escapeHtml(answeredCalls > 0 ? formatDuration(tool.waited_ms / answeredCalls) : 'no result')}</td>
        <td class="number">${escapeHtml(formatBytes(tool.result_json_bytes))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(tool.errors))}</td>
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>
        <th>Tool</th><th colspan="2">Calls</th><th class="number">Time until results</th>
        <th class="number">Average</th><th class="number">Size of results</th><th class="number">Errors</th>
      </tr></thead>
      <tbody>${toolRows}</tbody>
    </table></div>
    ${tools.length > shownTools.length ? showAllButton('tools', tools.length, 'tools') : ''}`;
}

function tokensByKindTable(tokensByKind, sessionTokens) {
  const largestKindTokens = Math.max(1, ...tokensByKind.map((kind) => kind.carried_tokens + kind.output_tokens));
  const kindRows = tokensByKind
    .map((kind) => {
      const kindTokens = kind.carried_tokens + kind.output_tokens;
      const { name, detail } = PIECE_KINDS.get(kind.kind) ?? { name: kind.kind, detail: '' };
      return `<tr>
        <td><div class="row-name">${escapeHtml(name)}</div><div class="row-detail">${escapeHtml(detail)}</div></td>
        <td class="meter-cell">${meter('neutral', kindTokens, largestKindTokens)}</td>
        <td class="number">${escapeHtml(formatCompactNumber(kindTokens))}</td>
        <td class="number">${escapeHtml(formatShare(kindTokens, sessionTokens))}</td>
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr><th>What was in the context</th><th colspan="2">Tokens</th><th class="number">Share of the session</th></tr></thead>
      <tbody>${kindRows}</tbody>
    </table></div>`;
}

function tokensByToolTable(tokensByTool, sessionTokens, showsEveryTool) {
  const largestOwnTokens = Math.max(1, ...tokensByTool.map((tool) => tool.result_tokens + tool.input_tokens));
  const shownTools = showsEveryTool ? tokensByTool : tokensByTool.slice(0, ROWS_SHOWN_BEFORE_SHOW_ALL);
  const toolRows = shownTools
    .map((tool) => {
      const ownTokens = tool.result_tokens + tool.input_tokens;
      const { name, detail } = toolName({ ...tool, main_thread_calls: tool.calls, waits_on_the_person: false });
      return `<tr>
        <td><div class="row-name">${escapeHtml(name)}</div>${detail ? `<div class="row-detail">${escapeHtml(detail)}</div>` : ''}</td>
        <td class="number">${escapeHtml(formatWholeNumber(tool.calls))}</td>
        <td class="meter-cell">${meter('neutral', ownTokens, largestOwnTokens)}</td>
        <td class="number">${escapeHtml(formatCompactNumber(ownTokens))}</td>
        <td class="number">${escapeHtml(formatShare(ownTokens, sessionTokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(tool.result_tokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(tool.input_tokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(tool.triggered_tokens))}</td>
        <td class="number">${escapeHtml(formatShare(tool.triggered_tokens, sessionTokens))}</td>
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>
        <th>Tool</th><th class="number">Calls</th><th colspan="2">Its results and calls</th><th class="number">Share</th>
        <th class="number">Results</th><th class="number">Calls written</th>
        <th class="number">Requests it set off</th><th class="number">Share</th>
      </tr></thead>
      <tbody>${toolRows}</tbody>
    </table></div>
    ${tokensByTool.length > shownTools.length ? showAllButton('tools by tokens', tokensByTool.length, 'tools') : ''}`;
}

function bashProgramsLargestFirst(bashByCommand) {
  const programsByName = new Map();
  for (const command of bashByCommand) {
    const program = programsByName.get(command.program) ?? {
      name: command.program,
      calls: command.program_calls,
      callsAlone: 0,
      resultEnteredAloneTokens: 0,
      resultTokens: 0,
      inputTokens: 0,
      subcommands: [],
    };
    program.callsAlone += command.calls_alone;
    program.resultEnteredAloneTokens += command.result_entered_alone_tokens;
    program.resultTokens += command.command_result_tokens;
    program.inputTokens += command.command_input_tokens;
    if (command.subcommand != null) {
      program.subcommands.push({ name: command.subcommand, tokens: command.command_result_tokens + command.command_input_tokens });
    }
    programsByName.set(command.program, program);
  }
  return [...programsByName.values()].sort(
    (first, second) => second.resultTokens + second.inputTokens - (first.resultTokens + first.inputTokens),
  );
}

function largestSubcommands(program) {
  const programTokens = program.resultTokens + program.inputTokens;
  const named = program.subcommands
    .slice(0, SUBCOMMANDS_NAMED_UNDER_A_PROGRAM)
    .map((subcommand) => `${subcommand.name} ${formatShare(subcommand.tokens, programTokens)}`);
  const notNamed = program.subcommands.length - named.length;
  return notNamed > 0 ? [...named, `${formatWholeNumber(notNamed)} more`].join(', ') : named.join(', ');
}

function bashByCommandTable(bashByCommand, sessionTokens, showsEveryProgram) {
  const programs = bashProgramsLargestFirst(bashByCommand);
  const largestProgramTokens = Math.max(1, ...programs.map((program) => program.resultTokens + program.inputTokens));
  const shownPrograms = showsEveryProgram ? programs : programs.slice(0, ROWS_SHOWN_BEFORE_SHOW_ALL);
  const programRows = shownPrograms
    .map((program) => {
      const programTokens = program.resultTokens + program.inputTokens;
      const subcommands = largestSubcommands(program);
      const averageResultAlone = program.callsAlone > 0 ? formatCompactNumber(program.resultEnteredAloneTokens / program.callsAlone) : 'never alone';
      return `<tr>
        <td><div class="row-name">${escapeHtml(program.name)}</div>${subcommands ? `<div class="row-detail">${escapeHtml(subcommands)}</div>` : ''}</td>
        <td class="number">${escapeHtml(formatWholeNumber(program.calls))}</td>
        <td class="meter-cell">${meter('neutral', programTokens, largestProgramTokens)}</td>
        <td class="number">${escapeHtml(formatCompactNumber(programTokens))}</td>
        <td class="number">${escapeHtml(formatShare(programTokens, sessionTokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(program.resultTokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(program.inputTokens))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(program.callsAlone))}</td>
        <td class="number">${escapeHtml(averageResultAlone)}</td>
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>
        <th>Program</th><th class="number">Calls it ran in</th><th colspan="2">Its results and calls</th><th class="number">Share</th>
        <th class="number">Results</th><th class="number">Calls written</th>
        <th class="number">Calls it ran alone in</th><th class="number">Average result alone</th>
      </tr></thead>
      <tbody>${programRows}</tbody>
    </table></div>
    ${programs.length > shownPrograms.length ? showAllButton('bash programs', programs.length, 'programs') : ''}`;
}

function tokensWithShare(tokens, whole) {
  return `<td class="number">${escapeHtml(formatCompactNumber(tokens))}<div class="row-detail">${escapeHtml(formatShare(tokens, whole))}</div></td>`;
}

function readBeforeCells(reads) {
  const seenBefore =
    reads.passage_tokens_another_agent_read +
    reads.passage_tokens_another_agent_wrote +
    reads.passage_tokens_from_an_earlier_context +
    reads.passage_tokens_still_in_context;
  return `<td class="number">${escapeHtml(formatCompactNumber(reads.result_tokens))}</td>
    ${tokensWithShare(reads.passage_tokens_another_agent_read, reads.result_tokens)}
    ${tokensWithShare(reads.passage_tokens_from_an_earlier_context, reads.result_tokens)}
    ${tokensWithShare(reads.passage_tokens_still_in_context, reads.result_tokens)}
    ${tokensWithShare(reads.passage_tokens_another_agent_wrote, reads.result_tokens)}
    ${tokensWithShare(Math.max(0, reads.result_tokens - seenBefore), reads.result_tokens)}`;
}

const READ_BEFORE_HEADINGS = `<th class="number">Result tokens</th>
  <th class="number">Another agent had read it</th>
  <th class="number">This agent had, before a compaction</th>
  <th class="number">Still in this agent's context</th>
  <th class="number">Another agent wrote it this session</th>
  <th class="number">New text</th>`;

function readBeforeTable(firstHeading, rows, nameOf) {
  const tableRows = rows
    .map(
      (row) => `<tr>
        <td><div class="row-name">${escapeHtml(nameOf(row))}</div></td>
        <td class="number">${escapeHtml(formatWholeNumber(row.results))}</td>
        ${readBeforeCells(row)}
      </tr>`,
    )
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr><th>${escapeHtml(firstHeading)}</th><th class="number">Results</th>${READ_BEFORE_HEADINGS}</tr></thead>
      <tbody>${tableRows}</tbody>
    </table></div>`;
}

function filesByAgentsTable(filesByAgents) {
  const mostAgentsCountedApart = Math.max(...filesByAgents.map((files) => files.agents_that_read_it));
  const tableRows = filesByAgents
    .map((files) => {
      const agents = files.agents_that_read_it === mostAgentsCountedApart && filesByAgents.length > 1 ? `${formatWholeNumber(files.agents_that_read_it)} or more` : formatWholeNumber(files.agents_that_read_it);
      return `<tr>
        <td>${escapeHtml(agents)}</td>
        <td class="number">${escapeHtml(formatWholeNumber(files.files))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(files.reads))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(files.result_tokens))}</td>
        ${tokensWithShare(files.passage_tokens_another_agent_read, files.result_tokens)}
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>
        <th>Agents that read the file</th><th class="number">Files</th><th class="number">Reads</th>
        <th class="number">Result tokens</th><th class="number">Another agent had read it</th>
      </tr></thead>
      <tbody>${tableRows}</tbody>
    </table></div>`;
}

function costliestFilesTable(costliestFiles, showsEveryFile) {
  const shownFiles = showsEveryFile ? costliestFiles : costliestFiles.slice(0, 10);
  const tableRows = shownFiles
    .map((file) => {
      const pathParts = file.path.split('/');
      return `<tr>
        <td><div class="row-name">${escapeHtml(pathParts.at(-1))}</div><div class="row-detail">${escapeHtml(pathParts.slice(0, -1).join('/'))}</div></td>
        <td class="number">${escapeHtml(formatWholeNumber(file.agents_that_read_it))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(file.reads))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(file.changes))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(file.result_tokens))}</td>
        ${tokensWithShare(file.passage_tokens_another_agent_read, file.result_tokens)}
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>
        <th>File</th><th class="number">Agents that read it</th><th class="number">Reads</th><th class="number">Changes</th>
        <th class="number">Result tokens</th><th class="number">Another agent had read it</th>
      </tr></thead>
      <tbody>${tableRows}</tbody>
    </table></div>
    ${costliestFiles.length > shownFiles.length ? showAllButton('costliest files', costliestFiles.length, 'files') : ''}`;
}

function whatWasRead(whatWasReadAccount, view) {
  const {
    by_tool: byTool,
    by_whether_the_agent_changed_the_file: byWhetherTheAgentChangedTheFile,
    files_by_agents_that_read_them: filesByAgents,
    costliest_files: costliestFiles,
  } = whatWasReadAccount;
  if (byTool.length === 0) {
    return '<p class="page-note">No tool results in this session to compare.</p>';
  }
  const linesSeenBefore = byTool.reduce((sum, reads) => sum + reads.line_tokens_seen_before, 0);
  const resultTokens = byTool.reduce((sum, reads) => sum + reads.result_tokens, 0);
  return `${readBeforeTable('Read through', byTool, (reads) => reads.read_through)}
    <p class="card-detail">Counting single lines instead of a line with the line before it, ${escapeHtml(formatShare(linesSeenBefore, resultTokens))} of all result tokens were text seen before.</p>
    ${byWhetherTheAgentChangedTheFile.length === 0 ? '' : `<h3 class="card-subtitle">Reads of a named file, by whether the agent changed that file</h3>
    <p class="card-detail">A change made by a script the agent ran is not seen, so the never changed row is overstated.</p>
    ${readBeforeTable('The agent that read the file', byWhetherTheAgentChangedTheFile, (reads) => (reads.agent_changed_a_file_it_read ? 'Changed it at some point' : 'Never changed it'))}`}
    ${filesByAgents.length === 0 ? '' : `<h3 class="card-subtitle">Files, by how many agents read them</h3>
    <p class="card-detail">The same file in two checkouts counts as two files here, which is why a file read by one agent can still hold text another agent had read.</p>
    ${filesByAgentsTable(filesByAgents)}
    <h3 class="card-subtitle">The files that cost the most to read</h3>
    ${costliestFilesTable(costliestFiles, view.everyRowShownFor.has('costliest files'))}`}`;
}

function costliestToolCallsTable(costliestToolCalls, showsEveryCall) {
  const shownCalls = showsEveryCall ? costliestToolCalls : costliestToolCalls.slice(0, 10);
  const callRows = shownCalls
    .map((call) => {
      const { name } = toolName({ ...call, calls: 1, main_thread_calls: 1, waits_on_the_person: false });
      const agent = call.is_main_thread ? 'Main thread' : call.agent_description || 'Subagent';
      return `<tr>
        <td><div class="row-name">${escapeHtml(name)}</div><div class="row-detail">${escapeHtml(call.what_it_did ?? 'no description in the transcript')}</div></td>
        <td>${escapeHtml(agent)}</td>
        <td class="number">${escapeHtml(formatMoment(call.called_ms))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(call.entered_tokens))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(call.requests_carried))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(call.tokens))}</td>
      </tr>`;
    })
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>
        <th>Tool call</th><th>Agent</th><th class="number">Called</th><th class="number">Size in the context</th>
        <th class="number">Requests it stayed for</th><th class="number">Tokens in all</th>
      </tr></thead>
      <tbody>${callRows}</tbody>
    </table></div>
    ${costliestToolCalls.length > shownCalls.length ? showAllButton('costliest tool calls', costliestToolCalls.length, 'tool calls') : ''}`;
}

function attachmentsTable(attachments) {
  const attachmentRows = attachments
    .map(
      (attachment) => `<tr>
        <td>${escapeHtml((attachment.attachment_kind ?? 'no kind').replaceAll('_', ' '))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(attachment.times))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(attachment.average_entered_tokens))}</td>
        <td class="number">${escapeHtml(formatCompactNumber(attachment.carried_tokens))}</td>
      </tr>`,
    )
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr><th>Attachment</th><th class="number">Times attached</th><th class="number">Average size</th><th class="number">Tokens in all</th></tr></thead>
      <tbody>${attachmentRows}</tbody>
    </table></div>`;
}

function whereTheTokensWent(account, view) {
  const {
    tokens_by_kind: tokensByKind,
    tokens_by_tool: tokensByTool,
    bash_by_command: bashByCommand,
    costliest_tool_calls: costliestToolCalls,
    attachments,
  } = account;
  if (tokensByKind.length === 0) {
    return '<p class="page-note">No requests in this session to account for.</p>';
  }
  const sessionTokens = tokensByKind.reduce((sum, kind) => sum + kind.carried_tokens + kind.output_tokens, 0);
  return `${tokensByKindTable(tokensByKind, sessionTokens)}
    <h3 class="card-subtitle">By tool</h3>
    <p class="card-detail">Its results and calls is what the tool itself put in the context. Requests it set off is the size of the requests made because the tool returned, which read the whole context again, so that column overlaps the others.</p>
    ${tokensByToolTable(tokensByTool, sessionTokens, view.everyRowShownFor.has('tools by tokens'))}
    ${bashByCommand.length === 0 ? '' : `<h3 class="card-subtitle">Bash, by program</h3>
    <p class="card-detail">The programs each Bash call ran, read from its command. A program that only reads a pipe is not counted, so git log piped into head is git log. A call that ran several programs is split among them in proportion to what each returns when it runs alone, so their figures are estimates. Under a program are its largest subcommands, as shares of the program.</p>
    ${bashByCommandTable(bashByCommand, sessionTokens, view.everyRowShownFor.has('bash programs'))}`}
    <h3 class="card-subtitle">The costliest single tool calls</h3>
    ${costliestToolCallsTable(costliestToolCalls, view.everyRowShownFor.has('costliest tool calls'))}
    <h3 class="card-subtitle">What the harness attached</h3>
    <p class="card-detail">Sizes at the start of a context are estimated from the tokens per byte this session measured elsewhere.</p>
    ${attachmentsTable(attachments)}`;
}

function whereTheTimeWent(session, time) {
  const fromTimestamps = statTiles([
    { label: 'Main thread, model working', value: formatDuration(time.main_thread_model_ms) },
    { label: 'Main thread, tools running', value: formatDuration(time.main_thread_tool_ms) },
    { label: 'Waiting on your answer', value: formatDuration(time.main_thread_waiting_on_the_person_ms) },
    { label: 'Subagents, model working', value: formatDuration(time.subagent_model_ms), note: 'added up across agents that ran side by side' },
  ]);
  const fromTheHarness = statTiles([
    { label: 'Session time', value: formatDuration(session.harness_total_duration_ms) },
    { label: 'Model time', value: formatDuration(session.harness_model_duration_ms) },
    { label: 'Tool time', value: formatDuration(session.harness_tool_duration_ms) },
  ]);
  return `<h3 class="card-subtitle">Measured by reeve from the transcript's timestamps</h3>${fromTimestamps}
    <h3 class="card-subtitle">The harness's own totals, as it last wrote them</h3>${fromTheHarness}`;
}

function sessionPage(account, view, chartWidth) {
  const { session, agents, launched_agents: launchedAgents, launched_by: launchedBy, tools, time, main_thread_requests: mainThreadRequests, compactions, hours } = account;
  const mainThread = agents.find((agent) => agent.is_main_thread);
  const subagentCount = agents.length - (mainThread ? 1 : 0);
  const sessionRequests = agents.reduce((sum, agent) => sum + agent.requests, 0);
  const sessionTokens = agents.reduce((sum, agent) => sum + tokensThroughTheModel(agent), 0);
  const cacheReadTokens = agents.reduce((sum, agent) => sum + agent.cache_read_tokens, 0);
  const headline = statTiles([
    { label: 'Cost at API prices', value: formatDollars(session.harness_cost_usd), note: "the harness's own figure, not a bill" },
    { label: 'Tokens through the model', value: formatCompactNumber(sessionTokens), note: `${formatShare(cacheReadTokens, sessionTokens)} read again from cache` },
    { label: 'Requests', value: formatWholeNumber(sessionRequests), note: `${formatWholeNumber(mainThread ? mainThread.requests : 0)} by the main thread` },
    { label: 'Subagents', value: formatWholeNumber(subagentCount) },
    { label: 'Messages to the main thread', value: formatWholeNumber(time.main_thread_prompts), note: 'yours, and notices the harness sent' },
  ]);
  return `<div class="page-head">
      <a class="back-link" href="#/">All sessions</a>
      <h1>${escapeHtml(sessionTitle(session))}</h1>
      <p class="page-detail">${escapeHtml(projectName(session))}, ${escapeHtml(formatMoment(session.first_record_ms))} to ${escapeHtml(formatMoment(session.last_record_ms))}</p>
      ${
        launchedBy
          ? `<p class="page-detail">Launched${launchedBy.kind ? ` as ${escapeHtml(launchedBy.kind)}` : ''} by <a class="inline-link" href="#/session/${escapeHtml(launchedBy.launching_session_id)}">${escapeHtml(launchedBy.launching_session_title || 'Untitled session')}</a></p>`
          : ''
      }
    </div>
    ${headline}
    ${card(
      'Where the tokens went',
      'Content costs tokens once when it enters a context and again at every later request, until a compaction removes it. Every token the session sent or received is counted once here, under the content it belongs to.',
      whereTheTokensWent(account, view),
    )}
    ${card(
      'What was read, and what had been read before',
      'Each tool result is compared with everything read or written earlier in the session, a line together with the line before it. Text that matches had been seen before: read by another agent, read by this agent before a compaction removed it, still in this agent\'s context, or written by another agent during the session. Tokens are what the results cost over their life in the context.',
      whatWasRead(account.what_was_read, view),
    )}
    ${
      launchedAgents.length > 0
        ? card(
            'Agents it launched as sessions of their own',
            `Each of these ${formatWholeNumber(launchedAgents.length)} agents ran as a session of its own, so its tokens are not in this session's figures. Open one to see its own accounts.`,
            launchedAgentsTable(launchedAgents),
          )
        : ''
    }
    ${card('Who spent it','Every agent in the session, largest first. Tokens through the model counts input, output, and everything written to or read from cache.', whoSpentIt(agents, view.everyRowShownFor.has('agents')))}
    ${card(
      'How large the main thread context was at each request',
      `Each step along the bottom is one request, so the filled area is everything the main thread sent to the model. ${formatWholeNumber(compactions.length)} compactions cut the context back down.`,
      contextChart(mainThreadRequests, chartWidth),
    )}
    ${card('Tokens through the model, per day', 'Days are in your local time.', tokensPerDayChart(hours, chartWidth))}
    ${card('Where the time went', 'The two sets of figures are measured differently and do not add up to each other yet.', whereTheTimeWent(session, time))}
    ${card('Tools, by time', 'Every tool called in the session, by the main thread and by subagents, and how long each took to return.', toolsTable(tools, view.everyRowShownFor.has('tools')))}`;
}

function sessionRow(session) {
  return {
    session_id: session.session_id,
    title: sessionTitle(session),
    project: projectName(session),
    last_record_ms: session.last_record_ms ?? 0,
    requests: session.requests,
    subagents: session.subagents,
    tokens: tokensThroughTheModel(session),
    harness_cost_usd: session.harness_cost_usd,
  };
}

function sessionsTable(sessions, view) {
  const filterText = view.filterText.trim().toLowerCase();
  const matchingRows = sessions
    .map(sessionRow)
    .filter((row) => !filterText || row.title.toLowerCase().includes(filterText) || row.project.toLowerCase().includes(filterText));
  const sortColumn = SESSION_COLUMNS.find((column) => column.key === view.sortKey);
  const direction = view.isDescending ? -1 : 1;
  matchingRows.sort((first, second) => {
    const firstValue = first[sortColumn.key];
    const secondValue = second[sortColumn.key];
    if (sortColumn.isNumber) {
      return ((firstValue ?? -1) - (secondValue ?? -1)) * direction;
    }
    return String(firstValue).localeCompare(String(secondValue)) * direction;
  });
  const shownRows = view.showsEverySession ? matchingRows : matchingRows.slice(0, SESSIONS_SHOWN_BEFORE_SHOW_ALL);
  const mostTokens = Math.max(1, ...matchingRows.map((row) => row.tokens));
  const headerCells = SESSION_COLUMNS.map((column) => {
    const isSorted = column.key === view.sortKey;
    const sortMark = isSorted ? (view.isDescending ? ' ↓' : ' ↑') : '';
    const span = column.key === 'tokens' ? ' colspan="2"' : '';
    return `<th class="sortable${column.isNumber && column.key !== 'tokens' ? ' number' : ''}${isSorted ? ' sorted' : ''}"${span} data-sort="${column.key}">${escapeHtml(column.label)}${sortMark}</th>`;
  }).join('');
  const bodyRows = shownRows
    .map(
      (row) => `<tr class="link-row" data-session="${escapeHtml(row.session_id)}">
        <td><div class="row-name">${escapeHtml(row.title)}</div></td>
        <td>${escapeHtml(row.project)}</td>
        <td class="number">${escapeHtml(row.last_record_ms ? formatMoment(row.last_record_ms) : 'not recorded')}</td>
        <td class="number">${escapeHtml(formatWholeNumber(row.requests))}</td>
        <td class="number">${escapeHtml(formatWholeNumber(row.subagents))}</td>
        <td class="meter-cell">${meter('neutral', row.tokens, mostTokens)}</td>
        <td class="number">${escapeHtml(formatCompactNumber(row.tokens))}</td>
        <td class="number">${escapeHtml(formatDollars(row.harness_cost_usd))}</td>
      </tr>`,
    )
    .join('');
  return `<div class="table-scroll"><table>
      <thead><tr>${headerCells}</tr></thead>
      <tbody>${bodyRows}</tbody>
    </table></div>
    ${matchingRows.length > shownRows.length ? showAllButton('sessions', matchingRows.length, 'sessions') : ''}`;
}

function overviewPage(overview, view, chartWidth) {
  const { totals, sessions } = overview;
  const allTokens = tokensThroughTheModel(totals);
  const headline = statTiles([
    { label: 'Sessions', value: formatWholeNumber(totals.sessions), note: `with ${formatWholeNumber(totals.subagents)} subagents` },
    { label: 'Tokens through the model', value: formatCompactNumber(allTokens), note: `${formatShare(totals.cache_read_tokens, allTokens)} read again from cache` },
    { label: 'Requests', value: formatWholeNumber(totals.requests) },
    {
      label: 'Cost at API prices',
      value: formatDollars(totals.harness_cost_usd),
      note: `the harness's own figure, recorded for ${formatWholeNumber(totals.sessions_with_a_harness_cost)} sessions`,
    },
  ]);
  return `<div class="page-head">
      <h1>All sessions</h1>
      <p class="page-detail">Every Claude Code transcript reeve has read on this machine.</p>
    </div>
    ${headline}
    ${card(
      'Tokens spent by agents, per day',
      'Every agent: subagents inside a session, and sessions another session launched. The sessions you talked to are not in it. Days are in your local time.',
      agentTokensPerDayChart(overview.agent_tokens_by_hour, chartWidth),
    )}
    ${card(
      'Tokens per agent',
      'One dot per agent, on the day it started, at the tokens it spent from its first message to its last. The tick across each day marks its middle agent: half spent more, half less. The scale steps by ten times.',
      tokensPerAgentChart(overview.agents, overview.sessions, view, chartWidth),
    )}
    <section class="card">
      <h2 class="card-title">Sessions</h2>
      <p class="card-detail">Open a session to see who spent it, how its context grew, and which tools it called.</p>
      <div class="table-tools">
        <input id="session-filter" class="filter-input" type="search" placeholder="Filter by title or project" value="${escapeHtml(view.filterText)}" aria-label="Filter sessions by title or project">
      </div>
      <div id="sessions-table">${sessionsTable(sessions, view)}</div>
    </section>`;
}

function showNote(note) {
  pageElement.innerHTML = `<p class="page-note">${escapeHtml(note)}</p>`;
}

function drawOverview() {
  pageElement.innerHTML = overviewPage(overviewView.overview, overviewView, chartWidthOnPage());
}

function drawSessionsTable() {
  document.getElementById('sessions-table').innerHTML = sessionsTable(overviewView.overview.sessions, overviewView);
}

function drawSession() {
  pageElement.innerHTML = sessionPage(sessionView.account, sessionView, chartWidthOnPage());
}

async function readJson(path, options) {
  const response = await fetch(path, options);
  if (!response.ok) {
    throw new Error(await response.text());
  }
  return response.json();
}

async function showCurrentPage() {
  hideTooltip();
  const sessionRoute = SESSION_ROUTE.exec(location.hash);
  try {
    if (sessionRoute) {
      if (!sessionView.account || sessionView.account.session.session_id !== sessionRoute[1]) {
        showNote('Reading the accounts for this session');
        sessionView.everyRowShownFor.clear();
      }
      sessionView.account = await readJson(`/api/session/${sessionRoute[1]}`);
      drawSession();
      return;
    }
    if (!overviewView.overview) {
      showNote('Reading the accounts');
    }
    overviewView.overview = await readJson('/api/overview');
    drawOverview();
  } catch (failure) {
    showNote(`Reeve could not read the accounts: ${failure.message}`);
  }
}

function redrawCurrentPage() {
  if (SESSION_ROUTE.test(location.hash) && sessionView.account) {
    drawSession();
  } else if (overviewView.overview) {
    drawOverview();
  }
}

function showTooltip(lines, pointerX, pointerY) {
  tooltipElement.replaceChildren(
    ...lines.map((line, linePosition) => {
      const lineElement = document.createElement('div');
      lineElement.textContent = line;
      if (linePosition === 0) {
        lineElement.className = 'tooltip-title';
      }
      return lineElement;
    }),
  );
  tooltipElement.hidden = false;
  const tooltipBox = tooltipElement.getBoundingClientRect();
  const fitsToTheRight = pointerX + TOOLTIP_OFFSET + tooltipBox.width <= window.innerWidth;
  const left = fitsToTheRight ? pointerX + TOOLTIP_OFFSET : pointerX - TOOLTIP_OFFSET - tooltipBox.width;
  const top = Math.min(pointerY + TOOLTIP_OFFSET, window.innerHeight - tooltipBox.height - TOOLTIP_OFFSET);
  tooltipElement.style.left = `${Math.max(0, left)}px`;
  tooltipElement.style.top = `${Math.max(0, top)}px`;
}

function hideTooltip() {
  tooltipElement.hidden = true;
  for (const hoverMarkId of ['context-crosshair', 'context-marker']) {
    document.getElementById(hoverMarkId)?.setAttribute('visibility', 'hidden');
  }
}

function pointAtContextChart(hitArea, pointerX, pointerY) {
  const { requests, plot, largestTick, lastRequestPosition, chartWidth } = contextChartOnPage;
  const chartBox = hitArea.ownerSVGElement.getBoundingClientRect();
  const xInChart = (pointerX - chartBox.left) * (chartWidth / chartBox.width);
  const requestPosition = Math.max(
    0,
    Math.min(requests.first_entry_ms.length - 1, Math.round(((xInChart - plot.left) / plot.width) * lastRequestPosition)),
  );
  const contextTokens = requests.context_tokens[requestPosition];
  const x = pixels(plot.left + (requestPosition / lastRequestPosition) * plot.width);
  const y = pixels(plot.baseline - (contextTokens / largestTick) * plot.height);
  const crosshair = document.getElementById('context-crosshair');
  crosshair.setAttribute('x1', x);
  crosshair.setAttribute('x2', x);
  crosshair.setAttribute('visibility', 'visible');
  const marker = document.getElementById('context-marker');
  marker.setAttribute('cx', x);
  marker.setAttribute('cy', y);
  marker.setAttribute('visibility', 'visible');
  showTooltip(
    [
      `Request ${formatWholeNumber(requestPosition + 1)} of ${formatWholeNumber(requests.first_entry_ms.length)}`,
      formatMoment(requests.first_entry_ms[requestPosition]),
      `Context ${formatCompactNumber(contextTokens)} tokens`,
      `Output ${formatCompactNumber(requests.output_tokens[requestPosition])} tokens`,
    ],
    pointerX,
    pointerY,
  );
}

function onPointerMove(event) {
  const target = event.target;
  if (target.id === 'context-hit-area' && contextChartOnPage) {
    pointAtContextChart(target, event.clientX, event.clientY);
    return;
  }
  const tip = target.dataset ? target.dataset.tip : undefined;
  if (tip) {
    showTooltip(tip.split('\n'), event.clientX, event.clientY);
    return;
  }
  hideTooltip();
}

function onClick(event) {
  const sortHeader = event.target.closest('[data-sort]');
  if (sortHeader) {
    const sortKey = sortHeader.dataset.sort;
    overviewView.isDescending = overviewView.sortKey === sortKey ? !overviewView.isDescending : true;
    overviewView.sortKey = sortKey;
    drawSessionsTable();
    return;
  }
  const showAll = event.target.closest('[data-show-all]');
  if (showAll) {
    if (showAll.dataset.showAll === 'sessions') {
      overviewView.showsEverySession = true;
      drawSessionsTable();
      return;
    }
    sessionView.everyRowShownFor.add(showAll.dataset.showAll);
    drawSession();
    return;
  }
  const colourBy = event.target.closest('[data-agent-colour-by]');
  if (colourBy) {
    overviewView.agentColourBy = colourBy.dataset.agentColourBy;
    drawOverview();
    return;
  }
  const showAgentSessions = event.target.closest('[data-show-agent-sessions]');
  if (showAgentSessions) {
    overviewView.hiddenAgentSessions =
      showAgentSessions.dataset.showAgentSessions === 'none'
        ? new Set(sessionsThatSpentTheMostThroughAgents(overviewView.overview.agents, overviewView.overview.sessions).map((session) => session.sessionId))
        : new Set();
    drawOverview();
    return;
  }
  const sessionToggle = event.target.closest('[data-toggle-agent-session]');
  if (sessionToggle) {
    const sessionId = sessionToggle.dataset.toggleAgentSession;
    if (overviewView.hiddenAgentSessions.has(sessionId)) {
      overviewView.hiddenAgentSessions.delete(sessionId);
    } else {
      overviewView.hiddenAgentSessions.add(sessionId);
    }
    drawOverview();
    return;
  }
  const sessionLink = event.target.closest('[data-session]');
  if (sessionLink) {
    location.hash = `#/session/${sessionLink.dataset.session}`;
  }
}

function onFilterInput(event) {
  if (event.target.id === 'session-filter') {
    overviewView.filterText = event.target.value;
    drawSessionsTable();
  }
}

async function readNewLines() {
  readNewLinesButton.disabled = true;
  readStatusElement.textContent = 'Reading new transcript lines';
  try {
    const parseRun = await readJson('/api/read-new-lines', { method: 'POST' });
    readStatusElement.textContent = parseRun.headline;
    await showCurrentPage();
  } catch (failure) {
    readStatusElement.textContent = `Reeve could not read them: ${failure.message}`;
  } finally {
    readNewLinesButton.disabled = false;
  }
}

let resizeTimer = null;

function onResize() {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(redrawCurrentPage, 150);
}

window.addEventListener('hashchange', showCurrentPage);
window.addEventListener('resize', onResize);
document.addEventListener('mousemove', onPointerMove);
document.addEventListener('click', onClick);
document.addEventListener('input', onFilterInput);
readNewLinesButton.addEventListener('click', readNewLines);
showCurrentPage();
