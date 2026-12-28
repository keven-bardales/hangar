import { branchPrefix, chatName, slug } from '../start';
import type { Worktree } from '../types';

const tree = (branch: string, repoPath = '/shop') => ({ branch, repoPath }) as Worktree;

test('a branch name comes from the first words, without accents or signs', () => {
  expect(slug('¿Podés arreglar el botón de pagar en el carrito?')).toBe('podes-arreglar-el-boton-de');
  expect(slug('  ...  ')).toBe('');
});

test('the prefix is the one the repository uses most', () => {
  const trees = [tree('main'), tree('alex/a'), tree('fix/b'), tree('alex/c'), tree('sam/x', '/api')];
  expect(branchPrefix(trees, '/shop')).toBe('alex/');
  expect(branchPrefix([tree('main')], '/shop')).toBe('feat/');
});

test('a chat is named by its first line, cut between words', () => {
  expect(chatName('Ideas para el logo\ny otra cosa')).toBe('Ideas para el logo');
  expect(chatName('una pregunta bastante larga sobre como funciona el inventario')).toBe('una pregunta bastante larga sobre como funciona');
});
