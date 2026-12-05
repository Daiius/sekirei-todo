'use server'

import { apiClient } from '@/lib/api';
import type { components } from '@/lib/api-schema';

type NewTask = components['schemas']['NewTask'];
type TaskPatch = components['schemas']['TaskPatch'];

export const getTasks = async () => {
  const client = await apiClient();
  const { data, response } = await client.GET('/tasks');
  if (!data) {
    if (response.status !== 401) {
      console.error(`error @ getTasks: code=${response.status}`);
    }
    return [];
  }
  return data;
}

export const updateTask = async ({ id, ...patch }: { id: number } & TaskPatch) => {
  const client = await apiClient();
  const { data, error, response } = await client.PATCH('/tasks/{id}', {
    params: { path: { id } },
    body: patch,
  });
  if (!data) {
    console.error(`error @ updateTask: code=${response.status}`, error);
    return undefined;
  }
  return data;
}

export const addTask = async (newTask: NewTask) => {
  const client = await apiClient();
  const { data, error, response } = await client.POST('/tasks', { body: newTask });
  if (!data) {
    console.error(`error @ addTask: code=${response.status}`, error);
    return undefined;
  }
  return data;
}

export const deleteTask = async (id: number) => {
  const client = await apiClient();
  const { response } = await client.DELETE('/tasks/{id}', {
    params: { path: { id } },
  });
  if (!response.ok) {
    console.error(`error @ deleteTask: code=${response.status}`);
  }
}
