/* The marble controller written by hand, to compare the compiler's output with. */
#include "marble.h"

static float limit(float value, float low, float high) {
  const float above = value > low ? value : low;
  return above < high ? above : high;
}

void marble_start(marble_tunables *tunables, marble_state *state) {
  const marble_state empty = {0};
  *state = empty;
  tunables->stiffness = 2.6f;
  tunables->damping = 1.1f;
}

void marble_step(const marble_inputs *inputs, const marble_tunables *tunables, marble_state *state,
                 marble_outputs *outputs) {
  if (state->tick == 0) {
    const float position = limit(inputs->position, -0.25f, 0.25f);
    const float target = limit(inputs->target, -0.2f, 0.2f);
    state->seen = state->seen * 0.54545456f + position * 0.45454547f;
    state->goal = state->goal * 0.7826087f + target * 0.2173913f;
    const float error = state->goal - state->seen;
    state->closing = (error - state->error) * 60.0f;
    state->error = error;
    state->total = state->next_total;
    state->next_total = limit(state->total + error * 0.016666668f, -0.05f, 0.05f);
  }
  const float push = state->error * limit(tunables->stiffness, 0.0f, 6.0f);
  const float brake = state->closing * limit(tunables->damping, 0.0f, 3.0f);
  outputs->tilt = limit(push + brake + state->total * 0.8f, -0.20943952f, 0.20943952f);
  state->tick = state->tick == 7 ? 0 : state->tick + 1;
}
