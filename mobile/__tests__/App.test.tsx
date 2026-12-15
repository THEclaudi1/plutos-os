import React from 'react';
import { render, screen } from '@testing-library/react-native';
import App from '../src/App';

test('shows the app name', async () => {
  await render(<App />);
  expect(screen.getByText('Plutos')).toBeOnTheScreen();
});
